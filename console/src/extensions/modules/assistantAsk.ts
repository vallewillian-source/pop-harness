import {
    createThread,
    deleteThread,
    newClientMessageId,
    sendMessage,
    sendUiResults,
    type AssistantStreamEvent,
    type AssistantThread,
    type AssistantUiResult,
    type SendMessageOptions,
} from "../../api/assistant";
import type { ModuleAssistantAskFn } from "./contract";

export type AssistantAskDeps = {
    createThread(org: string, signal?: AbortSignal): Promise<AssistantThread>;
    sendMessage(
        org: string,
        threadId: string,
        text: string,
        clientMessageId: string,
        options: SendMessageOptions,
    ): Promise<void>;
    sendUiResults(
        org: string,
        turnId: string,
        result: AssistantUiResult,
        signal?: AbortSignal,
    ): Promise<void>;
    deleteThread(org: string, threadId: string, signal?: AbortSignal): Promise<void>;
    newClientMessageId(): string;
};

const defaultDeps: AssistantAskDeps = {
    createThread: (org, signal) => createThread(org, undefined, signal),
    sendMessage,
    sendUiResults,
    deleteThread,
    newClientMessageId,
};

function throwIfAborted(signal?: AbortSignal): void {
    if (signal?.aborted) {
        throw new DOMException("aborted", "AbortError");
    }
}

export function createAssistantAsk(
    orgId: string,
    deps: AssistantAskDeps = defaultDeps,
): ModuleAssistantAskFn {
    return async (prompt: string, signal?: AbortSignal): Promise<string> => {
        if (typeof orgId !== "string" || orgId.trim() === "") {
            throw new Error("assistant org is required");
        }
        throwIfAborted(signal);
        let threadId: string | null = null;
        try {
            const thread = await deps.createThread(orgId, signal);
            threadId = thread.id;
            throwIfAborted(signal);
            let text = "";
            let turnId: string | null = null;
            let ended = false;
            let endState: string | null = null;
            let streamFailed = false;
            await deps.sendMessage(orgId, threadId, prompt, deps.newClientMessageId(), {
                signal,
                onEvent: (event: AssistantStreamEvent) => {
                    switch (event.type) {
                        case "message.start":
                            turnId = event.turnId;
                            break;
                        case "message.text":
                            text += event.delta;
                            break;
                        case "ui.request":
                            if (turnId !== null) {
                                void deps
                                    .sendUiResults(
                                        orgId,
                                        turnId,
                                        { call_id: event.callId, outcome: "unavailable" },
                                        signal,
                                    )
                                    .catch(() => undefined);
                            }
                            break;
                        case "message.end":
                            ended = true;
                            endState = event.state;
                            break;
                        case "error":
                            streamFailed = true;
                            break;
                        default:
                            break;
                    }
                },
            });
            throwIfAborted(signal);
            if (streamFailed) {
                throw new Error("assistant stream failed");
            }
            if (!ended || endState !== "done") {
                throw new Error("assistant turn did not complete");
            }
            return text;
        } finally {
            if (threadId !== null) {
                try {
                    await deps.deleteThread(orgId, threadId, signal);
                } catch {
                    throwIfAborted(signal);
                }
            }
        }
    };
}
