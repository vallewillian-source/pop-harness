import { createServer } from "node:http";

export const STUB_MODEL = "smoke-stub-model";
export const STUB_REPLY = "Smoke stub reply: the local model path works.";
export const STUB_KEY = "smoke-stub-key";

const CREATED = 1735689600;

function sendJson(response, status, body) {
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end(JSON.stringify(body));
}

function readBody(request) {
    return new Promise((resolvePromise, rejectPromise) => {
        const chunks = [];
        request.on("data", (chunk) => chunks.push(chunk));
        request.on("end", () => resolvePromise(Buffer.concat(chunks).toString("utf8")));
        request.on("error", rejectPromise);
    });
}

function contentPieces(text) {
    const pieces = [];
    let current = "";
    for (const char of text) {
        current += char;
        if (current.length >= 12 || char === " ") {
            pieces.push(current);
            current = "";
        }
    }
    if (current !== "") {
        pieces.push(current);
    }
    return pieces.length === 0 ? [text] : pieces;
}

export async function startFakeLlm() {
    const records = [];
    let sequence = 0;
    let stopped = false;

    async function handle(request, response) {
        try {
            const path = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
            if (request.method === "GET" && path === "/__smoke/health") {
                sendJson(response, 200, { ok: true });
                return;
            }
            if (request.method === "GET" && (path === "/v1/models" || path === "/models")) {
                records.push({
                    kind: "models",
                    authorization: typeof request.headers.authorization === "string",
                });
                sendJson(response, 200, {
                    object: "list",
                    data: [{ id: STUB_MODEL, object: "model", owned_by: "smoke" }],
                });
                return;
            }
            if (
                request.method !== "POST" ||
                (path !== "/v1/chat/completions" && path !== "/chat/completions")
            ) {
                sendJson(response, 404, { error: { message: "not found" } });
                return;
            }
            const text = await readBody(request);
            let parsed = null;
            try {
                parsed = JSON.parse(text);
            } catch {
                sendJson(response, 400, { error: { message: "invalid JSON body" } });
                return;
            }
            const body = parsed !== null && typeof parsed === "object" ? parsed : {};
            const model = typeof body.model === "string" && body.model !== "" ? body.model : STUB_MODEL;
            const streaming = body.stream === true;
            records.push({
                kind: "chat",
                model,
                stream: streaming,
                authorization: typeof request.headers.authorization === "string",
            });
            sequence += 1;
            const base = {
                id: `chatcmpl-smoke-${sequence}`,
                object: "chat.completion.chunk",
                created: CREATED,
                model,
            };
            if (!streaming) {
                sendJson(response, 200, {
                    id: base.id,
                    object: "chat.completion",
                    created: CREATED,
                    model,
                    choices: [
                        {
                            index: 0,
                            message: { role: "assistant", content: STUB_REPLY },
                            finish_reason: "stop",
                        },
                    ],
                    usage: { prompt_tokens: 8, completion_tokens: 8, total_tokens: 16 },
                });
                return;
            }
            response.writeHead(200, {
                "Content-Type": "text/event-stream",
                "Cache-Control": "no-cache",
            });
            const writePayload = (payload) => {
                response.write(`data: ${JSON.stringify(payload)}\n\n`);
            };
            writePayload({
                ...base,
                choices: [{ index: 0, delta: { role: "assistant", content: "" }, finish_reason: null }],
            });
            for (const piece of contentPieces(STUB_REPLY)) {
                writePayload({
                    ...base,
                    choices: [{ index: 0, delta: { content: piece }, finish_reason: null }],
                });
            }
            writePayload({
                ...base,
                choices: [{ index: 0, delta: {}, finish_reason: "stop" }],
                usage: { prompt_tokens: 8, completion_tokens: 8, total_tokens: 16 },
            });
            response.write("data: [DONE]\n\n");
            response.end();
        } catch {
            if (!response.headersSent) {
                sendJson(response, 500, { error: { message: "stub error" } });
            } else {
                response.end();
            }
        }
    }

    const server = createServer((request, response) => {
        void handle(request, response);
    });
    await new Promise((resolvePromise, rejectPromise) => {
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => resolvePromise());
    });
    const address = server.address();
    if (address === null || typeof address === "string") {
        throw new Error("fake LLM stub did not bind a port");
    }
    return {
        url: `http://127.0.0.1:${address.port}/v1`,
        model: STUB_MODEL,
        reply: STUB_REPLY,
        key: STUB_KEY,
        requests() {
            return records.map((record) => ({ ...record }));
        },
        async stop() {
            if (stopped) {
                return;
            }
            stopped = true;
            server.closeAllConnections();
            await new Promise((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        },
    };
}
