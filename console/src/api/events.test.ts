import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, setToken } from "./client";
import {
    BASE_RETRY_MS,
    MAX_RETRY_MS,
    ORG_EVENT_AGENT_AVATAR,
    ORG_EVENT_CONVERSATION_AVATAR,
    ORG_EVENT_MESSAGE_REACTIONS,
    ORG_EVENT_MESSAGE_UPDATED,
    backoffDelay,
    eventsPath,
    parseAgentAvatarEvent,
    parseAvatarEvent,
    parseMessageUpdatedEvent,
    parseOrgEventFrame,
    parseReactionEvent,
    readOrgEvents,
    reconnectOrgEventStream,
    streamOrgEvents,
    subscribeOrgEventStream,
    type OrgEvent,
} from "./events";
import { FakeServer, textStream } from "../testing/server";
import { isInternalEvent } from "../components/internal/internalData";

const encoder = new TextEncoder();
const CURSOR_HEADER = "x-org-events-cursor";

const REAL_INTERNAL_FRAME = [
    "id: 42",
    "event: message.created",
    'data: {"seq":42,"org_id":"org_1","conversation_id":"conv_internal","kind":"message.created","payload":{"conversation_id":"conv_internal","channel":"internal","message_id":"msg_internal","author_id":"user:operador","author_name":"Operador Local","participants":["user:operador","user:me"]},"created_at":1760000000000}',
].join("\n");

function heldStream(chunks: string[], onCancel?: () => void): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
        },
        cancel() {
            onCancel?.();
        },
    });
}

function immediate(): Promise<void> {
    return Promise.resolve();
}

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
});

describe("parseOrgEventFrame", () => {
    it("keeps the sequential id, the event name and the JSON payload", () => {
        const event = parseOrgEventFrame(
            'id: 7\nevent: message.created\ndata: {"conversation_id":"conv_1","direction":"in"}',
        );
        expect(event).toEqual({
            id: 7,
            kind: "message.created",
            conversationId: "conv_1",
            data: { conversation_id: "conv_1", direction: "in" },
        });
    });

    it("joins the data lines of a multi-line payload", () => {
        const event = parseOrgEventFrame('id: 2\nevent: conversation.updated\ndata: {"status":\ndata: "open"}');
        expect(event?.data).toEqual({ status: "open" });
    });

    it("ignores keep-alive comments and frames without data", () => {
        expect(parseOrgEventFrame(": keep-alive")).toBeNull();
        expect(parseOrgEventFrame("id: 9")).toBeNull();
    });

    it("delivers an unknown event instead of dropping it", () => {
        const event = parseOrgEventFrame('id: 12\nevent: custom.happened\ndata: {"value":1}');
        expect(event?.kind).toBe("custom.happened");
        expect(event?.data).toEqual({ value: 1 });
    });

    it("keeps the event when the payload is not JSON, with an empty object", () => {
        const event = parseOrgEventFrame("id: 4\nevent: read.updated\ndata: not-json");
        expect(event).toEqual({ id: 4, kind: "read.updated", conversationId: null, data: {} });
    });

    it("refuses a frame without a usable cursor", () => {
        expect(parseOrgEventFrame('id: abc\nevent: message.created\ndata: {"a":1}')).toBeNull();
    });

    it("exposes the fields nested under payload on the event data", () => {
        const event = parseOrgEventFrame(REAL_INTERNAL_FRAME);

        expect(event).not.toBeNull();
        expect(isInternalEvent(event!)).toBe(true);
        expect(event?.data["author_name"]).toBe("Operador Local");
        expect(event?.data["author_id"]).toBe("user:operador");
        expect(event?.data["channel"]).toBe("internal");
        expect(event?.data["participants"]).toEqual(["user:operador", "user:me"]);
        expect(event?.conversationId).toBe("conv_internal");
        expect(event?.data["conversation_id"]).toBe("conv_internal");
        expect(event?.data["seq"]).toBe(42);
        expect(event?.data["kind"]).toBe("message.created");
        expect(event?.data["created_at"]).toBe(1760000000000);
    });

    it("keeps the envelope when payload is absent or not a plain object", () => {
        expect(
            parseOrgEventFrame('id: 8\nevent: message.created\ndata: {"conversation_id":"conv_1"}')
                ?.data,
        ).toEqual({ conversation_id: "conv_1" });
        expect(
            parseOrgEventFrame(
                'id: 8\nevent: message.created\ndata: {"conversation_id":"conv_1","payload":null}',
            )?.data,
        ).toEqual({ conversation_id: "conv_1", payload: null });
        expect(
            parseOrgEventFrame(
                'id: 8\nevent: message.created\ndata: {"conversation_id":"conv_1","payload":"text"}',
            )?.data,
        ).toEqual({ conversation_id: "conv_1", payload: "text" });
        expect(
            parseOrgEventFrame(
                'id: 8\nevent: message.created\ndata: {"conversation_id":"conv_1","payload":[1,2]}',
            )?.data,
        ).toEqual({ conversation_id: "conv_1", payload: [1, 2] });
    });

    it("never lets a payload key hide the envelope conversation id", () => {
        const event = parseOrgEventFrame(
            'id: 9\nevent: message.created\ndata: {"seq":9,"conversation_id":"conv_envelope","payload":{"conversation_id":"conv_payload","channel":"internal"}}',
        );

        expect(event?.conversationId).toBe("conv_envelope");
        expect(event?.data["conversation_id"]).toBe("conv_envelope");
        expect(event?.data["channel"]).toBe("internal");
    });
});

describe("message.reactions events", () => {
    const frame = [
        "id: 11",
        "event: message.reactions",
        'data: {"seq":11,"conversation_id":"conv_1","kind":"message.reactions","payload":{"conversation_id":"conv_1","message_id":"msg_1","revision":4},"created_at":1760000000000}',
    ].join("\n");

    it("carries only the conversation, message and revision ids", () => {
        const event = parseOrgEventFrame(frame);
        expect(event?.kind).toBe(ORG_EVENT_MESSAGE_REACTIONS);
        expect(parseReactionEvent(event!)).toEqual({
            conversationId: "conv_1",
            messageId: "msg_1",
            revision: 4,
        });
    });

    it("refuses other kinds and malformed references", () => {
        const base: OrgEvent = {
            id: 1,
            kind: ORG_EVENT_MESSAGE_REACTIONS,
            conversationId: "conv_1",
            data: { conversation_id: "conv_1", message_id: "msg_1", revision: 1 },
        };
        expect(parseReactionEvent({ ...base, kind: "message.created" })).toBeNull();
        expect(
            parseReactionEvent({ ...base, data: { conversation_id: "conv_1", revision: 1 } }),
        ).toBeNull();
        expect(
            parseReactionEvent({
                ...base,
                data: { conversation_id: "conv_1", message_id: "msg_1", revision: "1" },
            }),
        ).toBeNull();
        expect(
            parseReactionEvent({
                ...base,
                conversationId: "conv_other",
            }),
        ).toBeNull();
    });
});

describe("conversation.avatar events", () => {
    const frame = [
        "id: 12",
        "event: conversation.avatar",
        'data: {"seq":12,"org_id":"org_1","conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"contact","version":"abc123"},"created_at":1760000000000}',
    ].join("\n");

    it("carries the conversation, kind and version from the nested payload", () => {
        expect(ORG_EVENT_CONVERSATION_AVATAR).toBe("conversation.avatar");
        const event = parseOrgEventFrame(frame);
        expect(event?.kind).toBe(ORG_EVENT_CONVERSATION_AVATAR);
        expect(parseAvatarEvent(event!)).toEqual({
            conversationId: "conv_1",
            kind: "contact",
            version: "abc123",
        });
    });

    it("parses a null version as absent", () => {
        const event = parseOrgEventFrame(
            'id: 13\nevent: conversation.avatar\ndata: {"seq":13,"conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"contact","version":null}}',
        );
        expect(parseAvatarEvent(event!)).toEqual({
            conversationId: "conv_1",
            kind: "contact",
            version: null,
        });
    });

    it("accepts the account kind and flat payloads", () => {
        const nested = parseOrgEventFrame(
            'id: 14\nevent: conversation.avatar\ndata: {"seq":14,"conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"account","version":"acc1"}}',
        );
        expect(parseAvatarEvent(nested!)).toEqual({
            conversationId: "conv_1",
            kind: "account",
            version: "acc1",
        });
        expect(
            parseAvatarEvent({
                id: 15,
                kind: ORG_EVENT_CONVERSATION_AVATAR,
                conversationId: "conv_1",
                data: { kind: "contact", version: "flat1" },
            }),
        ).toEqual({ conversationId: "conv_1", kind: "contact", version: "flat1" });
    });

    it("ignores other kinds, unknown payload kinds and malformed payloads", () => {
        const base: OrgEvent = {
            id: 1,
            kind: ORG_EVENT_CONVERSATION_AVATAR,
            conversationId: "conv_1",
            data: { conversation_id: "conv_1", payload: { kind: "contact", version: "v1" } },
        };
        expect(parseAvatarEvent({ ...base, kind: "conversation.updated" })).toBeNull();
        expect(parseAvatarEvent({ ...base, conversationId: null })).toBeNull();
        expect(parseAvatarEvent({ ...base, conversationId: "" })).toBeNull();
        expect(
            parseAvatarEvent({ ...base, data: { payload: { kind: "group", version: "v1" } } }),
        ).toBeNull();
        expect(parseAvatarEvent({ ...base, data: {} })).toBeNull();
        expect(
            parseAvatarEvent({ ...base, data: { payload: { kind: "contact", version: "" } } }),
        ).toBeNull();
        expect(
            parseAvatarEvent({ ...base, data: { payload: { kind: "contact", version: 4 } } }),
        ).toBeNull();
        expect(parseAvatarEvent({ ...base, data: { payload: { kind: "contact" } } })).toBeNull();
    });
});

describe("agent.avatar events", () => {
    const frame = [
        "id: 21",
        "event: agent.avatar",
        'data: {"seq":21,"org_id":"org_1","kind":"agent.avatar","payload":{"agent_id":"ag_1","avatar_version":"abc123","avatar_border_color":"teal"},"created_at":1760000000000}',
    ].join("\n");

    it("carries the agent id, avatar version and border color from the nested payload", () => {
        expect(ORG_EVENT_AGENT_AVATAR).toBe("agent.avatar");
        const event = parseOrgEventFrame(frame);
        expect(event?.kind).toBe(ORG_EVENT_AGENT_AVATAR);
        expect(event?.conversationId).toBeNull();
        expect(parseAgentAvatarEvent(event!)).toEqual({
            agentId: "ag_1",
            avatarVersion: "abc123",
            avatarBorderColor: "teal",
        });
    });

    it("parses null version and color as absent and accepts flat payloads", () => {
        expect(
            parseAgentAvatarEvent({
                id: 22,
                kind: ORG_EVENT_AGENT_AVATAR,
                conversationId: null,
                data: { agent_id: "ag_2", avatar_version: null, avatar_border_color: null },
            }),
        ).toEqual({ agentId: "ag_2", avatarVersion: null, avatarBorderColor: null });
        expect(
            parseAgentAvatarEvent({
                id: 23,
                kind: ORG_EVENT_AGENT_AVATAR,
                conversationId: null,
                data: { agent_id: "ag_3" },
            }),
        ).toEqual({ agentId: "ag_3", avatarVersion: null, avatarBorderColor: null });
    });

    it("refuses other kinds and malformed references", () => {
        const base: OrgEvent = {
            id: 1,
            kind: ORG_EVENT_AGENT_AVATAR,
            conversationId: null,
            data: { agent_id: "ag_1", avatar_version: "v1", avatar_border_color: "blue" },
        };
        expect(parseAgentAvatarEvent({ ...base, kind: "conversation.avatar" })).toBeNull();
        expect(parseAgentAvatarEvent({ ...base, data: { avatar_version: "v1" } })).toBeNull();
        expect(
            parseAgentAvatarEvent({ ...base, data: { agent_id: "", avatar_version: "v1" } }),
        ).toBeNull();
        expect(
            parseAgentAvatarEvent({ ...base, data: { agent_id: "ag_1", avatar_version: 4 } }),
        ).toBeNull();
        expect(
            parseAgentAvatarEvent({ ...base, data: { agent_id: "ag_1", avatar_version: "" } }),
        ).toBeNull();
        expect(
            parseAgentAvatarEvent({
                ...base,
                data: { agent_id: "ag_1", avatar_version: "v1", avatar_border_color: 4 },
            }),
        ).toBeNull();
    });
});

describe("paths and backoff", () => {
    it("encodes the organization in the feed path and adds the head start option", () => {
        expect(eventsPath("a/b")).toBe("/admin/v1/orgs/a%2Fb/events");
        expect(eventsPath("org_1", true)).toBe("/admin/v1/orgs/org_1/events?from=head");
    });

    it("doubles the delay up to the ceiling", () => {
        expect(backoffDelay(0)).toBe(BASE_RETRY_MS);
        expect(backoffDelay(1)).toBe(BASE_RETRY_MS * 2);
        expect(backoffDelay(3)).toBe(BASE_RETRY_MS * 8);
        expect(backoffDelay(50)).toBe(MAX_RETRY_MS);
        expect(backoffDelay(10, 1_000)).toBe(1_000);
    });
});

describe("readOrgEvents", () => {
    it("delivers every frame, even split across chunks and with CRLF", async () => {
        const received: OrgEvent[] = [];
        const body = textStream([
            'id: 1\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n',
            "\nid: 2\r\nevent: conversation.updated\r\ndata: {}\r\n\r\n",
        ]);

        await readOrgEvents(body, (event) => received.push(event));

        expect(received.map((event) => event.id)).toEqual([1, 2]);
        expect(received[0]?.kind).toBe("message.created");
    });

    it("cancels the reader and stops when the signal aborts", async () => {
        let cancelled = false;
        const controller = new AbortController();
        const received: OrgEvent[] = [];
        const body = heldStream(
            ['id: 1\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n'],
            () => {
                cancelled = true;
            },
        );

        const reading = readOrgEvents(
            body,
            (event) => {
                received.push(event);
                controller.abort();
            },
            controller.signal,
        );

        await reading;
        expect(received).toHaveLength(1);
        expect(cancelled).toBe(true);
    });
});

describe("streamOrgEvents", () => {
    it("opens the feed with the bearer token and no cursor on the first call", async () => {
        setToken("token_human");
        const server = new FakeServer()
            .respond("GET", "/events", { status: 200, stream: heldStream([]) })
            .install();
        const controller = new AbortController();

        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onOpen: () => controller.abort(),
            onEvent: () => undefined,
        });

        const [call] = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(call?.url).toContain("?from=head");
        expect(call?.headers["authorization"]).toBe("Bearer token_human");
        expect(call?.headers["accept"]).toBe("text/event-stream");
        expect(call?.headers["last-event-id"]).toBeUndefined();
    });

    it("reconnects from the last delivered id and keeps an unknown event", async () => {
        const server = new FakeServer();
        let round = 0;
        server.respond("GET", "/events", () => {
            round += 1;
            return round === 1
                ? {
                      status: 200,
                      stream: textStream([
                          'id: 4\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                          'id: 5\nevent: custom.happened\ndata: {"value":1}\n\n',
                      ]),
                  }
                : {
                      status: 200,
                      stream: heldStream([
                          'id: 6\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                      ]),
                  };
        });
        server.install();

        const controller = new AbortController();
        const received: OrgEvent[] = [];
        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onEvent: (event) => {
                received.push(event);
                if (event.id === 6) controller.abort();
            },
        });

        expect(received.map((event) => event.id)).toEqual([4, 5, 6]);
        expect(received[1]?.kind).toBe("custom.happened");

        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.url).toContain("?from=head");
        expect(calls[0]?.headers["last-event-id"]).toBeUndefined();
        expect(calls[1]?.url).not.toContain("from=head");
        expect(calls[1]?.headers["last-event-id"]).toBe("5");
    });

    it("learns the starting cursor from the header and replays after it when the stream drops before any event", async () => {
        const server = new FakeServer();
        let round = 0;
        server.respond("GET", "/events", () => {
            round += 1;
            return round === 1
                ? {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "7" },
                      stream: textStream([]),
                  }
                : {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "7" },
                      stream: heldStream([
                          'id: 8\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                          'id: 9\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                      ]),
                  };
        });
        server.install();

        const controller = new AbortController();
        const received: OrgEvent[] = [];
        const cursors: number[] = [];
        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onCursor: (value) => cursors.push(value),
            onEvent: (event) => {
                received.push(event);
                if (event.id === 9) controller.abort();
            },
        });

        expect(cursors).toEqual([7]);
        expect(received.map((event) => event.id)).toEqual([8, 9]);
        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.url).toContain("?from=head");
        expect(calls[0]?.headers["last-event-id"]).toBeUndefined();
        expect(calls[1]?.url).not.toContain("from=head");
        expect(calls[1]?.headers["last-event-id"]).toBe("7");
    });

    it("keeps the delivered cursor when the header reports an older value", async () => {
        const server = new FakeServer();
        let round = 0;
        server.respond("GET", "/events", () => {
            round += 1;
            return round === 1
                ? {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "10" },
                      stream: textStream([
                          'id: 11\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                      ]),
                  }
                : {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "9" },
                      stream: heldStream([
                          'id: 12\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                      ]),
                  };
        });
        server.install();

        const controller = new AbortController();
        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onEvent: (event) => {
                if (event.id === 12) controller.abort();
            },
        });

        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(calls).toHaveLength(2);
        expect(calls[1]?.headers["last-event-id"]).toBe("11");
    });

    it("ignores an invalid cursor header and keeps starting at the head", async () => {
        const server = new FakeServer();
        let round = 0;
        server.respond("GET", "/events", () => {
            round += 1;
            return round === 1
                ? {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "not-a-cursor" },
                      stream: textStream([]),
                  }
                : {
                      status: 200,
                      headers: { [CURSOR_HEADER]: "-2" },
                      stream: heldStream([
                          'id: 3\nevent: message.created\ndata: {"conversation_id":"conv_1"}\n\n',
                      ]),
                  };
        });
        server.install();

        const controller = new AbortController();
        const received: OrgEvent[] = [];
        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onEvent: (event) => {
                received.push(event);
                controller.abort();
            },
        });

        expect(received.map((event) => event.id)).toEqual([3]);
        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/events");
        expect(calls).toHaveLength(2);
        expect(calls[1]?.url).toContain("?from=head");
        expect(calls[1]?.headers["last-event-id"]).toBeUndefined();
    });

    it("cancels the open connection when the signal aborts", async () => {
        let cancelled = false;
        const server = new FakeServer()
            .respond("GET", "/events", {
                status: 200,
                stream: heldStream(["id: 1\nevent: message.created\ndata: {}\n\n"], () => {
                    cancelled = true;
                }),
            })
            .install();

        const controller = new AbortController();
        await streamOrgEvents("org_1", {
            signal: controller.signal,
            delay: immediate,
            onEvent: () => controller.abort(),
        });

        expect(cancelled).toBe(true);
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });

    it("does not retry an authentication failure", async () => {
        setToken("expired");
        const server = new FakeServer()
            .respond("GET", "/events", { status: 401, body: { code: "unauthorized", message: "no" } })
            .install();

        await expect(
            streamOrgEvents("org_1", {
                signal: new AbortController().signal,
                delay: immediate,
                onEvent: () => undefined,
            }),
        ).rejects.toBeInstanceOf(ApiError);

        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });
});

type ManualStream = {
    stream: ReadableStream<Uint8Array>;
    push: (frame: string) => void;
    cancelled: () => boolean;
};

function manualStream(): ManualStream {
    let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
    let cancelled = false;
    const stream = new ReadableStream<Uint8Array>({
        start(value) {
            controller = value;
        },
        cancel() {
            cancelled = true;
        },
    });
    return {
        stream,
        push: (frame) => controller?.enqueue(encoder.encode(frame)),
        cancelled: () => cancelled,
    };
}

function messageFrame(id: number, conversation: string): string {
    return `id: ${id}\nevent: message.created\ndata: {"conversation_id":"${conversation}","direction":"in"}\n\n`;
}

async function waitForCondition(condition: () => boolean): Promise<void> {
    for (let attempt = 0; attempt < 200; attempt += 1) {
        if (condition()) return;
        await new Promise((resolve) => setTimeout(resolve, 5));
    }
    throw new Error("condition not met");
}

describe("shared org event stream", () => {
    it("opens one connection for subscribers of the same org and closes it on the last unsubscribe", async () => {
        const source = manualStream();
        const server = new FakeServer()
            .respond("GET", "/events", { status: 200, stream: source.stream })
            .install();
        const first: OrgEvent[] = [];
        const second: OrgEvent[] = [];
        const leaveFirst = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onEvent: (item) => first.push(item),
        });
        const leaveSecond = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onEvent: (item) => second.push(item),
        });

        await waitForCondition(() => server.callsFor("GET", "/events").length === 1);
        source.push(messageFrame(1, "conv_a"));
        await waitForCondition(() => first.length === 1 && second.length === 1);
        expect(first.map((item) => item.id)).toEqual([1]);
        expect(second.map((item) => item.id)).toEqual([1]);

        leaveFirst();
        source.push(messageFrame(2, "conv_a"));
        await waitForCondition(() => second.length === 2);
        expect(first.map((item) => item.id)).toEqual([1]);
        expect(source.cancelled()).toBe(false);
        expect(server.callsFor("GET", "/events")).toHaveLength(1);

        leaveSecond();
        await waitForCondition(() => source.cancelled());
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
    });

    it("restarts the shared stream on reconnect from the last delivered event", async () => {
        const streams = [manualStream(), manualStream()];
        let request = 0;
        const server = new FakeServer()
            .respond("GET", "/events", () => {
                const source = streams[Math.min(request, 1)]!;
                request += 1;
                return { status: 200, stream: source.stream };
            })
            .install();
        const opened: number[] = [];
        const received: number[] = [];
        const leaveFirst = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onOpen: () => opened.push(1),
            onEvent: (item) => received.push(item.id),
        });
        const leaveSecond = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onOpen: () => opened.push(2),
            onEvent: (item) => received.push(item.id),
        });

        await waitForCondition(() => opened.includes(1) && opened.includes(2));
        sourcePush(streams[0]!, 3);
        await waitForCondition(() => received.length === 2);
        expect(opened).toContain(2);

        reconnectOrgEventStream("org_1");
        await waitForCondition(() => server.callsFor("GET", "/events").length === 2);
        const calls = server.callsFor("GET", "/events");
        expect(calls[1]?.headers["last-event-id"]).toBe("3");
        await waitForCondition(() => streams[0]!.cancelled());

        sourcePush(streams[1]!, 4);
        await waitForCondition(() => received.length === 4);
        expect(received).toEqual([3, 3, 4, 4]);

        leaveFirst();
        leaveSecond();
        await waitForCondition(() => streams[1]!.cancelled());
    });

    it("remembers the cursor advertised by the response header for a manual reconnect", async () => {
        const streams = [manualStream(), manualStream()];
        let request = 0;
        const server = new FakeServer()
            .respond("GET", "/events", () => {
                const source = streams[Math.min(request, 1)]!;
                request += 1;
                return {
                    status: 200,
                    headers: { [CURSOR_HEADER]: "4" },
                    stream: source.stream,
                };
            })
            .install();
        const opened: number[] = [];
        const leave = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onOpen: () => opened.push(1),
            onEvent: () => undefined,
        });

        await waitForCondition(
            () => opened.length === 1 && server.callsFor("GET", "/events").length === 1,
        );
        reconnectOrgEventStream("org_1");
        await waitForCondition(() => server.callsFor("GET", "/events").length === 2);
        const calls = server.callsFor("GET", "/events");
        expect(calls[0]?.url).toContain("?from=head");
        expect(calls[0]?.headers["last-event-id"]).toBeUndefined();
        expect(calls[1]?.url).not.toContain("from=head");
        expect(calls[1]?.headers["last-event-id"]).toBe("4");
        leave();
        await waitForCondition(() => streams[1]!.cancelled());
    });

    it("keeps one registry per organization and notifies a late subscriber of the open status", async () => {
        const firstOrg = manualStream();
        const secondOrg = manualStream();
        const server = new FakeServer()
            .respond("GET", "/orgs/org_1/events", { status: 200, stream: firstOrg.stream })
            .respond("GET", "/orgs/org_2/events", { status: 200, stream: secondOrg.stream })
            .install();
        const firstReceived: number[] = [];
        const secondReceived: number[] = [];
        const leaveFirst = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onEvent: (item) => firstReceived.push(item.id),
        });
        const leaveSecond = subscribeOrgEventStream("org_2", {
            delay: immediate,
            onEvent: (item) => secondReceived.push(item.id),
        });

        await waitForCondition(
            () =>
                server.callsFor("GET", "/orgs/org_1/events").length === 1 &&
                server.callsFor("GET", "/orgs/org_2/events").length === 1,
        );
        let lateOpened = false;
        const lateReceived: number[] = [];
        const leaveLate = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onOpen: () => {
                lateOpened = true;
            },
            onEvent: (item) => lateReceived.push(item.id),
        });
        await waitForCondition(() => lateOpened);
        expect(server.callsFor("GET", "/orgs/org_1/events")).toHaveLength(1);

        firstOrg.push(messageFrame(1, "conv_a"));
        await waitForCondition(() => firstReceived.length === 1 && lateReceived.length === 1);
        expect(secondReceived).toEqual([]);

        leaveFirst();
        expect(firstOrg.cancelled()).toBe(false);
        leaveLate();
        await waitForCondition(() => firstOrg.cancelled());
        expect(secondOrg.cancelled()).toBe(false);
        leaveSecond();
        await waitForCondition(() => secondOrg.cancelled());
    });

    it("reports a terminal failure to every subscriber", async () => {
        const server = new FakeServer()
            .respond("GET", "/events", {
                status: 401,
                body: { code: "unauthorized", message: "no" },
            })
            .install();
        const failures: unknown[] = [];
        const leaveFirst = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onEvent: () => undefined,
            onFailure: (error) => failures.push(error),
        });
        const leaveSecond = subscribeOrgEventStream("org_1", {
            delay: immediate,
            onEvent: () => undefined,
            onFailure: (error) => failures.push(error),
        });

        await waitForCondition(() => failures.length === 2);
        expect(failures[0]).toBeInstanceOf(ApiError);
        expect(server.callsFor("GET", "/events")).toHaveLength(1);
        leaveFirst();
        leaveSecond();
    });
});

describe("parseMessageUpdatedEvent", () => {
    const updated: OrgEvent = {
        id: 7,
        kind: ORG_EVENT_MESSAGE_UPDATED,
        conversationId: "conv_1",
        data: { conversation_id: "conv_1", message_id: "msg_1" },
    };

    it("reads the conversation and message identifiers", () => {
        expect(ORG_EVENT_MESSAGE_UPDATED).toBe("message.updated");
        expect(parseMessageUpdatedEvent(updated)).toEqual({
            conversationId: "conv_1",
            messageId: "msg_1",
        });
    });

    it("rejects other kinds, missing identifiers and conversation mismatches", () => {
        expect(parseMessageUpdatedEvent({ ...updated, kind: "message.created" })).toBeNull();
        expect(parseMessageUpdatedEvent({ ...updated, conversationId: null })).toBeNull();
        expect(parseMessageUpdatedEvent({ ...updated, conversationId: "" })).toBeNull();
        expect(parseMessageUpdatedEvent({ ...updated, data: { conversation_id: "conv_1" } })).toBeNull();
        expect(
            parseMessageUpdatedEvent({
                ...updated,
                data: { conversation_id: "conv_2", message_id: "msg_1" },
            }),
        ).toBeNull();
        expect(
            parseMessageUpdatedEvent({ ...updated, data: { conversation_id: "conv_1", message_id: 42 } }),
        ).toBeNull();
    });

    it("parses a real message.updated frame through the payload merge", () => {
        const event = parseOrgEventFrame(
            [
                "id: 9",
                "event: message.updated",
                'data: {"seq":9,"org_id":"org_1","conversation_id":"conv_9","kind":"message.updated","payload":{"message_id":"msg_9"},"created_at":1760000000000}',
            ].join("\n"),
        );
        expect(event).not.toBeNull();
        expect(parseMessageUpdatedEvent(event as OrgEvent)).toEqual({
            conversationId: "conv_9",
            messageId: "msg_9",
        });
    });
});

function sourcePush(source: ManualStream, id: number): void {
    source.push(messageFrame(id, "conv_a"));
}
