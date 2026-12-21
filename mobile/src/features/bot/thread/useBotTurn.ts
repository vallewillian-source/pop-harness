import { useCallback, useEffect, useRef, useState } from "react";
import {
    cancelTurn,
    newClientMessageId,
    sendMessage,
    sendUiResults,
    type AssistantStreamEvent,
} from "@console/api/assistant";
import { useI18n } from "../../../i18n";
import { peekPendingBotContext, takePendingBotContext } from "../context/botContext";
import { publishBotTrayUpdate } from "../tray/trayUpdates";
import {
    appendBotMessages,
    botThreadMessages,
    patchBotMessage,
    useBotThreadMessages,
    type BotChatMessage,
} from "./threadMessages";

function isAbort(error: unknown): boolean {
    if (typeof DOMException !== "undefined" && error instanceof DOMException) {
        return error.name === "AbortError";
    }
    return (
        typeof error === "object" &&
        error !== null &&
        (error as { name?: unknown }).name === "AbortError"
    );
}

export type BotTurnState = {
    messages: BotChatMessage[];
    streaming: boolean;
    error: string | null;
    send: (text: string) => Promise<boolean>;
    stop: () => Promise<void>;
    clearError: () => void;
};

export function useBotTurn(orgId: string, threadId: string): BotTurnState {
    const { translate } = useI18n();
    const messages = useBotThreadMessages(threadId);
    const [streaming, setStreaming] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const streamingRef = useRef(false);
    const sendingRef = useRef(false);
    const turnRef = useRef<string | null>(null);
    const abortRef = useRef<AbortController | null>(null);

    useEffect(
        () => () => {
            const turn = turnRef.current;
            abortRef.current?.abort();
            abortRef.current = null;
            streamingRef.current = false;
            turnRef.current = null;
            if (turn !== null) {
                void cancelTurn(orgId, turn).catch(() => undefined);
            }
        },
        [orgId, threadId],
    );

    const handleEvent = useCallback(
        (assistantId: string, event: AssistantStreamEvent) => {
            switch (event.type) {
                case "message.start":
                    turnRef.current = event.turnId;
                    break;
                case "message.text":
                    patchBotMessage(threadId, assistantId, (message) => ({
                        ...message,
                        text: `${message.text}${event.delta}`,
                    }));
                    break;
                case "ui.request": {
                    const turn = turnRef.current;
                    if (turn !== null) {
                        void sendUiResults(orgId, turn, {
                            call_id: event.callId,
                            outcome: "unavailable",
                        }).catch(() => {
                            setError(translate("assistant.error"));
                        });
                    }
                    break;
                }
                case "tray.update":
                    publishBotTrayUpdate(threadId, event.items);
                    break;
                case "message.end":
                    patchBotMessage(threadId, assistantId, (message) => ({
                        ...message,
                        pending: false,
                        resources: event.resources ?? message.resources,
                    }));
                    if (event.state === "failed") {
                        setError(
                            event.reason === null || event.reason === ""
                                ? translate("assistant.error")
                                : event.reason,
                        );
                    }
                    streamingRef.current = false;
                    turnRef.current = null;
                    setStreaming(false);
                    break;
                case "error":
                    setError(
                        event.message === "" ? translate("assistant.error") : event.message,
                    );
                    patchBotMessage(threadId, assistantId, { pending: false });
                    streamingRef.current = false;
                    turnRef.current = null;
                    setStreaming(false);
                    break;
            }
        },
        [orgId, threadId, translate],
    );

    const send = useCallback(
        async (text: string): Promise<boolean> => {
            const content = text.trim();
            if (content === "" || sendingRef.current) return false;
            sendingRef.current = true;
            setError(null);
            const clientId = newClientMessageId();
            const assistantId = `assistant-${clientId}`;
            const createdAt = Date.now();
            appendBotMessages(threadId, [
                { id: `user-${clientId}`, role: "user", text: content, createdAt },
                { id: assistantId, role: "assistant", text: "", createdAt, pending: true },
            ]);
            setStreaming(true);
            streamingRef.current = true;
            turnRef.current = null;
            const controller = new AbortController();
            abortRef.current = controller;
            const context = peekPendingBotContext(threadId);
            try {
                await sendMessage(orgId, threadId, content, clientId, {
                    signal: controller.signal,
                    context: context ?? undefined,
                    onEvent: (event) => handleEvent(assistantId, event),
                });
                if (context !== null) takePendingBotContext(threadId);
                return true;
            } catch (failure) {
                if (!isAbort(failure)) {
                    setError(translate("assistant.error"));
                    patchBotMessage(threadId, assistantId, { pending: false });
                }
                return false;
            } finally {
                sendingRef.current = false;
                streamingRef.current = false;
                turnRef.current = null;
                abortRef.current = null;
                setStreaming(false);
            }
        },
        [handleEvent, orgId, threadId, translate],
    );

    const stop = useCallback(async (): Promise<void> => {
        if (!streamingRef.current) return;
        const turn = turnRef.current;
        abortRef.current?.abort();
        abortRef.current = null;
        streamingRef.current = false;
        turnRef.current = null;
        setStreaming(false);
        const pending = [...botThreadMessages(threadId)]
            .reverse()
            .find((message) => message.pending === true);
        if (pending !== undefined) {
            patchBotMessage(threadId, pending.id, { pending: false });
        }
        appendBotMessages(threadId, [
            {
                id: `system-stopped-${Date.now()}`,
                role: "system",
                text: translate("assistant.stopped"),
                createdAt: Date.now(),
            },
        ]);
        if (turn !== null) {
            try {
                await cancelTurn(orgId, turn);
            } catch {
                return;
            }
        }
    }, [orgId, threadId, translate]);

    const clearError = useCallback(() => setError(null), []);

    return { messages, streaming, error, send, stop, clearError };
}
