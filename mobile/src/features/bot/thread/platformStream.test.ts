jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import { configurePlatform, platform } from "@console/platform";
import {
    cancelTurn,
    sendMessage,
    sendUiResults,
    type AssistantStreamEvent,
} from "@console/api/assistant";

const encoder = new TextEncoder();

function sse(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

function responseWith(chunks: string[]): Response {
    const body = new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) {
                controller.enqueue(encoder.encode(chunk));
            }
            controller.close();
        },
    });
    return new Response(body, {
        status: 200,
        headers: { "content-type": "text/event-stream" },
    });
}

const defaults = platform();

afterEach(() => {
    configurePlatform(defaults);
});

describe("assistant transport on the mobile platform", () => {
    it("streams the assistant turn through the platform streamFetch", async () => {
        const streamFetch = jest.fn(async () =>
            responseWith([
                sse("message.start", {
                    thread_id: "t1",
                    turn_id: "turn-1",
                    message_id: "m1",
                }),
                sse("message.text", { delta: "Hel" }),
                sse("message.text", { delta: "lo" }),
                sse("ui.request", {
                    call_id: "call-1",
                    actions: [{ type: "fill", id: "field", value: "x" }],
                }),
                sse("message.end", {
                    turn_id: "turn-1",
                    state: "done",
                    reason: null,
                    resources: [{ kind: "conversation", ref: "conv_1", title: "One" }],
                }),
            ]),
        );
        const fetch = jest.fn(async () => responseWith([]));
        configurePlatform({
            streamFetch: streamFetch as unknown as typeof fetch,
            fetch: fetch as unknown as typeof fetch,
        });
        const events: AssistantStreamEvent[] = [];
        await sendMessage("org_1", "t1", "Hello", "client-1", {
            onEvent: (event) => events.push(event),
        });
        expect(streamFetch).toHaveBeenCalledTimes(1);
        const [url, init] = streamFetch.mock.calls[0] as unknown as [string, RequestInit];
        expect(url).toBe("/admin/v1/orgs/org_1/assistant/threads/t1/messages");
        expect(init.method).toBe("POST");
        expect(JSON.parse(String(init.body))).toEqual({
            text: "Hello",
            client_message_id: "client-1",
        });
        expect(events.map((event) => event.type)).toEqual([
            "message.start",
            "message.text",
            "message.text",
            "ui.request",
            "message.end",
        ]);
        const end = events[4];
        expect(end?.type === "message.end" ? end.resources : null).toEqual([
            { kind: "conversation", ref: "conv_1", title: "One" },
        ]);
        expect(fetch).not.toHaveBeenCalled();
    });

    it("ignores tool events the client does not know", async () => {
        const streamFetch = jest.fn(async () =>
            responseWith([
                sse("message.start", {
                    thread_id: "t1",
                    turn_id: "turn-tools",
                    message_id: "m1",
                }),
                sse("tool.start", { id: "tool-1", tool: "query" }),
                sse("message.text", { delta: "Looking that up." }),
                sse("tool.end", { id: "tool-1", tool: "query", state: "ok" }),
                sse("message.end", {
                    turn_id: "turn-tools",
                    state: "done",
                    reason: null,
                    resources: [],
                }),
            ]),
        );
        configurePlatform({
            streamFetch: streamFetch as unknown as typeof fetch,
            fetch: jest.fn(async () => responseWith([])) as unknown as typeof fetch,
        });
        const events: AssistantStreamEvent[] = [];
        await sendMessage("org_1", "t1", "Look it up", "client-2", {
            onEvent: (event) => events.push(event),
        });
        expect(events.map((event) => event.type)).toEqual([
            "message.start",
            "message.text",
            "message.end",
        ]);
    });

    it("sends ui results and cancels turns through the platform fetch", async () => {
        const fetch = jest.fn(async () => new Response(null, { status: 200 }));
        configurePlatform({ fetch: fetch as unknown as typeof fetch });
        await sendUiResults("org_1", "turn-1", { call_id: "call-1", outcome: "unavailable" });
        await cancelTurn("org_1", "turn-1");
        expect(fetch).toHaveBeenCalledTimes(2);
        const [resultUrl, resultInit] = fetch.mock.calls[0] as unknown as [string, RequestInit];
        expect(resultUrl).toBe("/admin/v1/orgs/org_1/assistant/turns/turn-1/ui-results");
        expect(resultInit.method).toBe("POST");
        expect(JSON.parse(String(resultInit.body))).toEqual({
            call_id: "call-1",
            outcome: "unavailable",
        });
        const [cancelUrl, cancelInit] = fetch.mock.calls[1] as unknown as [string, RequestInit];
        expect(cancelUrl).toBe("/admin/v1/orgs/org_1/assistant/turns/turn-1/cancel");
        expect(cancelInit.method).toBe("POST");
    });
});
