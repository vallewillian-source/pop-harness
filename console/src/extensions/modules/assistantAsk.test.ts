import { describe, expect, it, vi } from "vitest";
import type {
    AssistantStreamEvent,
    AssistantThread,
    SendMessageOptions,
} from "../../api/assistant";
import { createAssistantAsk, type AssistantAskDeps } from "./assistantAsk";

const ORG = "org_1";
const THREAD_ID = "thread_1";

function thread(): AssistantThread {
    return {
        id: THREAD_ID,
        title: "",
        status: "open",
        conversation_id: "",
        created_at: 1,
        updated_at: 1,
        version: 1,
    };
}

type SendCall = {
    org: string;
    threadId: string;
    text: string;
    clientMessageId: string;
    options: SendMessageOptions;
};

function fakeDeps(
    events: AssistantStreamEvent[],
    overrides: Partial<AssistantAskDeps> = {},
): AssistantAskDeps & {
    sent: SendCall[];
    deleted: { org: string; threadId: string; signal?: AbortSignal }[];
} {
    const sent: SendCall[] = [];
    const deleted: { org: string; threadId: string; signal?: AbortSignal }[] = [];
    const deps: AssistantAskDeps = {
        createThread: vi.fn(async () => thread()),
        sendMessage: vi.fn(
            async (
                org: string,
                threadId: string,
                text: string,
                clientMessageId: string,
                options: SendMessageOptions,
            ) => {
                sent.push({ org, threadId, text, clientMessageId, options });
                for (const event of events) {
                    options.onEvent(event);
                }
            },
        ),
        sendUiResults: vi.fn(async () => undefined),
        deleteThread: vi.fn(
            async (org: string, threadId: string, signal?: AbortSignal) => {
                deleted.push({ org, threadId, signal });
            },
        ),
        newClientMessageId: () => "client_1",
        ...overrides,
    };
    return Object.assign(deps, { sent, deleted });
}

function doneEvents(...deltas: string[]): AssistantStreamEvent[] {
    return [
        { type: "message.text", delta: deltas[0] ?? "" },
        ...deltas.slice(1).map((delta) => ({ type: "message.text" as const, delta })),
        { type: "message.end", turnId: "turn_1", state: "done", reason: null },
    ];
}

describe("createAssistantAsk", () => {
    it("returns the streamed reply text and removes the ephemeral thread", async () => {
        const deps = fakeDeps(doneEvents("the ", "answer"));
        const ask = createAssistantAsk(ORG, deps);
        const controller = new AbortController();

        await expect(ask("  the question  ", controller.signal)).resolves.toBe("the answer");

        expect(deps.createThread).toHaveBeenCalledWith(ORG, controller.signal);
        expect(deps.sent).toHaveLength(1);
        expect(deps.sent[0]?.org).toBe(ORG);
        expect(deps.sent[0]?.threadId).toBe(THREAD_ID);
        expect(deps.sent[0]?.text).toBe("  the question  ");
        expect(deps.sent[0]?.clientMessageId).toBe("client_1");
        expect(deps.sent[0]?.options.signal).toBe(controller.signal);
        expect(deps.deleted).toEqual([{ org: ORG, threadId: THREAD_ID, signal: controller.signal }]);
    });

    it("rejects with an abort error before creating a thread when the signal already fired", async () => {
        const deps = fakeDeps(doneEvents("answer"));
        const ask = createAssistantAsk(ORG, deps);
        const controller = new AbortController();
        controller.abort();

        await expect(ask("the question", controller.signal)).rejects.toMatchObject({
            name: "AbortError",
        });
        expect(deps.createThread).not.toHaveBeenCalled();
        expect(deps.deleted).toEqual([]);
    });

    it("stops before sending when the signal fires while the thread is created", async () => {
        const controller = new AbortController();
        const deps = fakeDeps(doneEvents("answer"), {
            createThread: vi.fn(async () => {
                controller.abort();
                return thread();
            }),
        });
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question", controller.signal)).rejects.toMatchObject({
            name: "AbortError",
        });
        expect(deps.sendMessage).not.toHaveBeenCalled();
        expect(deps.deleteThread).toHaveBeenCalledWith(ORG, THREAD_ID, controller.signal);
    });

    it("propagates an abort raised during the turn and still removes the thread", async () => {
        const controller = new AbortController();
        const deps = fakeDeps([], {
            sendMessage: vi.fn(
                async (
                    _org: string,
                    _threadId: string,
                    _text: string,
                    _clientMessageId: string,
                    options: SendMessageOptions,
                ) => {
                    controller.abort();
                    if (options.signal?.aborted) {
                        throw new DOMException("aborted", "AbortError");
                    }
                },
            ),
        });
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question", controller.signal)).rejects.toMatchObject({
            name: "AbortError",
        });
        expect(deps.deleteThread).toHaveBeenCalledWith(ORG, THREAD_ID, controller.signal);
    });

    it("rejects when the stream reports an error", async () => {
        const deps = fakeDeps([
            { type: "message.text", delta: "part" },
            { type: "error", code: "turn_failed", message: "boom" },
        ]);
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).rejects.toThrow("assistant stream failed");
        expect(deps.deleteThread).toHaveBeenCalledWith(ORG, THREAD_ID, undefined);
    });

    it("rejects when the turn ends in a failed state", async () => {
        const deps = fakeDeps([
            { type: "message.text", delta: "part" },
            { type: "message.end", turnId: "turn_1", state: "failed", reason: "no model" },
        ]);
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).rejects.toThrow("assistant turn did not complete");
    });

    it("rejects when the stream ends without a completion event", async () => {
        const deps = fakeDeps([{ type: "message.text", delta: "part" }]);
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).rejects.toThrow("assistant turn did not complete");
    });

    it("answers a ui request as unavailable and still returns the reply text", async () => {
        const controller = new AbortController();
        const deps = fakeDeps([
            { type: "message.start", threadId: THREAD_ID, turnId: "turn_9", messageId: "msg_1" },
            { type: "ui.request", callId: "call_1", actions: [] },
            { type: "message.text", delta: "text answer" },
            { type: "message.end", turnId: "turn_9", state: "done", reason: null },
        ]);
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question", controller.signal)).resolves.toBe("text answer");
        expect(deps.sendUiResults).toHaveBeenCalledWith(
            ORG,
            "turn_9",
            { call_id: "call_1", outcome: "unavailable" },
            controller.signal,
        );
    });

    it("rejects when the thread cannot be created and sends nothing", async () => {
        const deps = fakeDeps(doneEvents("answer"), {
            createThread: vi.fn(async () => {
                throw new Error("denied");
            }),
        });
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).rejects.toThrow("denied");
        expect(deps.sendMessage).not.toHaveBeenCalled();
        expect(deps.deleteThread).not.toHaveBeenCalled();
    });

    it("rejects when sending fails and still removes the thread", async () => {
        const deps = fakeDeps([], {
            sendMessage: vi.fn(async () => {
                throw new Error("network");
            }),
        });
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).rejects.toThrow("network");
        expect(deps.deleteThread).toHaveBeenCalledWith(ORG, THREAD_ID, undefined);
    });

    it("returns the reply text when removing the thread fails", async () => {
        const deps = fakeDeps(doneEvents("answer"), {
            deleteThread: vi.fn(async () => {
                throw new Error("remove failed");
            }),
        });
        const ask = createAssistantAsk(ORG, deps);

        await expect(ask("the question")).resolves.toBe("answer");
    });

    it("rejects without any call when the org is blank", async () => {
        const deps = fakeDeps(doneEvents("answer"));
        const ask = createAssistantAsk("  ", deps);

        await expect(ask("the question")).rejects.toThrow("assistant org is required");
        expect(deps.createThread).not.toHaveBeenCalled();
    });
});
