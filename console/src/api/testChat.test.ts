
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../i18n";
import { sendTestMessage, parseFrame, readFlow, type TurnEvent } from "./testChat";

const codificador = new TextEncoder();

function chunkFlow(chunks: string[]): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start(controller) {
            for (const chunk of chunks) {
                controller.enqueue(codificador.encode(chunk));
            }
            controller.close();
        },
    });
}

describe("interpretarQuadro", () => {
    it("lê o nome do evento e o JSON da linha data", () => {
        const event = parseFrame('id: 3\nevent: texto\ndata: {"delta":"olá"}');
        expect(event).toEqual({ kind: "texto", id: "3", data: { delta: "olá" } });
    });

    it("ignora o ping e os comentários, que não são do turno", () => {
        expect(parseFrame(": comentário do servidor")).toBeNull();
        expect(parseFrame("event: ping\ndata: {}")).toBeNull();
    });

    it("mantém o texto cru quando a linha data não é JSON", () => {
        const event = parseFrame("event: erro\ndata: não é json");
        expect(event?.data).toBe("não é json");
    });
});

describe("lerFluxo", () => {
    it("entrega os eventos na ordem, mesmo quando um quadro chega partido", async () => {
        const received: TurnEvent[] = [];
        const body = chunkFlow([
            'id: 1\nevent: mensagem\ndata: {"text":"oi"}\n\nid: 2\nevent: inicio\n',
            'data: {"turn_id":"t1"}\n\nid: 3\nevent: texto\r\ndata: {"delta":"Re',
            'cebi"}\r\n\r\nevent: fim\ndata: {"state":"done"}\n\n',
        ]);

        await readFlow(body, (event) => received.push(event));

        expect(received.map((event) => event.kind)).toEqual(["mensagem", "inicio", "texto", "fim"]);
        expect(received[2]?.data).toEqual({ delta: "Recebi" });
        expect(received[3]?.data).toEqual({ state: "done" });
    });

    it("entrega o último quadro mesmo quando o fluxo acaba sem a linha em branco", async () => {
        const received: TurnEvent[] = [];
        await readFlow(chunkFlow(["event: fim\ndata: {\"state\":\"failed\"}"]), (event) =>
            received.push(event),
        );
        expect(received).toHaveLength(1);
        expect(received[0]?.kind).toBe("fim");
    });

    it("aborto para a leitura com AbortError e não entrega mais eventos", async () => {
        const controller = new AbortController();
        const received: TurnEvent[] = [];
        const body = new ReadableStream<Uint8Array>({
            start(c) {
                c.enqueue(codificador.encode('event: texto\ndata: {"delta":"a"}\n\n'));
                controller.abort();
                c.enqueue(codificador.encode('event: texto\ndata: {"delta":"b"}\n\n'));
            },
        });

        await expect(readFlow(body, (event) => received.push(event), controller.signal)).rejects.toMatchObject({
            name: "AbortError",
        });
        expect(received.length).toBeLessThanOrEqual(1);
    });
});

describe("I18N-10: erro do turno sem eventos no idioma ativo", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
        setLocale("pt-BR");
    });

    it("a frase do erro segue o catálogo em pt-BR e en-US", async () => {
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => new Response(null, { status: 200 })),
        );
        const send = (text: string) =>
            sendTestMessage("org_1", "ag_1", "conv_1", { text, files: [] }, { "onEvent": () => undefined });

        await expect(send("oi")).rejects.toThrow("a resposta do turno não trouxe eventos");
        setLocale("en-US");
        await expect(send("oi")).rejects.toThrow("the turn response brought no events");
    });
});
