
import { afterEach, describe, expect, it, vi } from "vitest";
import { sendTestMessage, parseFrame, readFlow, type TurnEvent } from "./testChat";

const encoder = new TextEncoder();

function chunkFlow(chunks: string[]): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) {
                controller.enqueue(encoder.encode(chunk));
            }
            controller.close();
        },
    });
}

describe("parseFrame", () => {
    it("reads the event name and the JSON of the data line", () => {
        const event = parseFrame('id: 3\nevent: texto\ndata: {"delta":"hello"}');
        expect(event).toEqual({ kind: "texto", id: "3", data: { delta: "hello" } });
    });

    it("ignores the ping and the comments, which are not from the turn", () => {
        expect(parseFrame(": server comment")).toBeNull();
        expect(parseFrame("event: ping\ndata: {}")).toBeNull();
    });

    it("keeps the raw text when the data line is not JSON", () => {
        const event = parseFrame("event: erro\ndata: not json");
        expect(event?.data).toBe("not json");
    });
});

describe("readFlow", () => {
    it("delivers the events in order, even when a frame arrives split", async () => {
        const received: TurnEvent[] = [];
        const body = chunkFlow([
            'id: 1\nevent: mensagem\ndata: {"text":"hi"}\n\nid: 2\nevent: inicio\n',
            'data: {"turn_id":"t1"}\n\nid: 3\nevent: texto\r\ndata: {"delta":"Rece',
            'ived"}\r\n\r\nevent: fim\ndata: {"state":"done"}\n\n',
        ]);

        await readFlow(body, (event) => received.push(event));

        expect(received.map((event) => event.kind)).toEqual(["mensagem", "inicio", "texto", "fim"]);
        expect(received[2]?.data).toEqual({ delta: "Received" });
        expect(received[3]?.data).toEqual({ state: "done" });
    });

    it("delivers the last frame even when the flow ends without the blank line", async () => {
        const received: TurnEvent[] = [];
        await readFlow(chunkFlow(["event: fim\ndata: {\"state\":\"failed\"}"]), (event) =>
            received.push(event),
        );
        expect(received).toHaveLength(1);
        expect(received[0]?.kind).toBe("fim");
    });

    it("abort stops the read with AbortError and delivers no more events", async () => {
        const controller = new AbortController();
        const received: TurnEvent[] = [];
        const body = new ReadableStream<Uint8Array>({
            start(c) {
                c.enqueue(encoder.encode('event: texto\ndata: {"delta":"a"}\n\n'));
                controller.abort();
                c.enqueue(encoder.encode('event: texto\ndata: {"delta":"b"}\n\n'));
            },
        });

        await expect(readFlow(body, (event) => received.push(event), controller.signal)).rejects.toMatchObject({
            name: "AbortError",
        });
        expect(received.length).toBeLessThanOrEqual(1);
    });
});

describe("turn error with no events", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("the error phrase comes from the catalogue", async () => {
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => new Response(null, { status: 200 })),
        );
        const send = (text: string) =>
            sendTestMessage("org_1", "ag_1", "conv_1", { text, files: [] }, { "onEvent": () => undefined });

        await expect(send("hi")).rejects.toThrow("the turn response brought no events");
    });
});
