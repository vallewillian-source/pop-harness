import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";

export type TranscriptionRecord = {
    receivedAt: string;
    model: string;
    format: string;
    audioBytes: number;
    zeroDataRetention: boolean;
    hasAuth: boolean;
};

export type TranscriptionStub = {
    url: string;
    model: string;
    keyEnv: string;
    requests(): Promise<TranscriptionRecord[]>;
    reset(): Promise<void>;
    stop(): Promise<void>;
};

const MODEL = "e2e/whisper";
const KEY_ENV = "POPH_E2E_TRANSCRIPTION_KEY";

async function readBody(request: IncomingMessage): Promise<Buffer> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk as Uint8Array));
    }
    return Buffer.concat(chunks);
}

function sendJson(response: ServerResponse, status: number, value: unknown): void {
    const body = JSON.stringify(value);
    response.writeHead(status, { "content-type": "application/json" });
    response.end(body);
}

function decodedBytes(data: string): number {
    if (data === "") {
        return 0;
    }
    try {
        return Buffer.from(data, "base64").length;
    } catch {
        return 0;
    }
}

export async function startTranscriptionStub(): Promise<TranscriptionStub> {
    const records: TranscriptionRecord[] = [];
    const server: Server = createServer((request, response) => {
        void (async () => {
            const path = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
            if (request.method === "POST" && path === "/__e2e/transcription/reset") {
                records.length = 0;
                sendJson(response, 200, { ok: true });
                return;
            }
            if (request.method === "GET" && path === "/__e2e/transcription/requests") {
                sendJson(response, 200, records.map((record) => ({ ...record })));
                return;
            }
            if (request.method !== "POST" || path !== "/audio/transcriptions") {
                sendJson(response, 404, { error: "not_found" });
                return;
            }
            let model = MODEL;
            let format = "";
            let audioBytes = 0;
            let zeroDataRetention = false;
            try {
                const parsed = JSON.parse((await readBody(request)).toString("utf8")) as Record<string, unknown>;
                if (typeof parsed.model === "string" && parsed.model !== "") {
                    model = parsed.model;
                }
                const inputAudio =
                    parsed.input_audio !== null && typeof parsed.input_audio === "object"
                        ? (parsed.input_audio as Record<string, unknown>)
                        : {};
                if (typeof inputAudio.format === "string") {
                    format = inputAudio.format;
                }
                if (typeof inputAudio.data === "string") {
                    audioBytes = decodedBytes(inputAudio.data);
                }
                const provider =
                    parsed.provider !== null && typeof parsed.provider === "object"
                        ? (parsed.provider as Record<string, unknown>)
                        : {};
                zeroDataRetention = provider.zdr === true;
            } catch {
                sendJson(response, 400, { error: "invalid json" });
                return;
            }
            records.push({
                receivedAt: new Date().toISOString(),
                model,
                format,
                audioBytes,
                zeroDataRetention,
                hasAuth: typeof request.headers.authorization === "string",
            });
            sendJson(response, 200, {
                text: `Transcribed audio (${audioBytes} bytes).`,
                language: "pt",
                seconds: 1,
                cost_micros: 42,
            });
        })().catch(() => {
            if (!response.headersSent) {
                sendJson(response, 500, { error: "stub error" });
            } else {
                response.end();
            }
        });
    });
    await new Promise<void>((resolve) => {
        server.listen(0, "127.0.0.1", resolve);
    });
    const address = server.address();
    const port = address !== null && typeof address === "object" ? address.port : 0;
    const url = `http://127.0.0.1:${port}`;
    return {
        url,
        model: MODEL,
        keyEnv: KEY_ENV,
        requests: async () => {
            const response = await fetch(`${url}/__e2e/transcription/requests`, {
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`transcription requests answered HTTP ${response.status}`);
            }
            return (await response.json()) as TranscriptionRecord[];
        },
        reset: async () => {
            const response = await fetch(`${url}/__e2e/transcription/reset`, {
                method: "POST",
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`transcription reset answered HTTP ${response.status}`);
            }
        },
        stop: async () => {
            await new Promise<void>((resolve) => {
                server.close(() => resolve());
                server.closeAllConnections();
            });
        },
    };
}
