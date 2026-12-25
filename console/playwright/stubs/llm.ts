import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { decide, type RawMessage, type RawTool } from "./llm-rules";

export interface LlmRecord {
    model: string | null;
    messages: RawMessage[];
    tools: RawTool[];
}

export interface LlmStub {
    url: string;
    model: string;
    keyEnv: string;
    keyValue: string;
    requests(): Promise<LlmRecord[]>;
    reset(): Promise<void>;
    stop(): Promise<void>;
}

const DEFAULT_MODEL = "stub-llm";
const DEFAULT_KEY_ENV = "POPH_E2E_LLM_KEY";
const LOCAL_KEY_VALUE = "e2e-stub-key";
const CREATED = 1735689600;
const SLOW_DELAY_MS = 100;

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === "object" && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function asList(value: unknown): Record<string, unknown>[] {
    if (!Array.isArray(value)) {
        return [];
    }
    const out: Record<string, unknown>[] = [];
    for (const item of value) {
        const record = asRecord(item);
        if (record) {
            out.push(record);
        }
    }
    return out;
}

function copyRecords(records: LlmRecord[]): LlmRecord[] {
    return records.map((record) => JSON.parse(JSON.stringify(record)) as LlmRecord);
}

function sendJson(response: ServerResponse, status: number, body: unknown): void {
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end(JSON.stringify(body));
}

function codePointSlices(text: string, size: number): string[] {
    const points = [...text];
    const pieces: string[] = [];
    for (let index = 0; index < points.length; index += size) {
        pieces.push(points.slice(index, index + size).join(""));
    }
    return pieces.length === 0 ? [""] : pieces;
}

function argumentPieces(json: string): string[] {
    const points = [...json];
    if (points.length <= 1) {
        return [json];
    }
    const third = Math.max(1, Math.ceil(points.length / 3));
    const pieces = [
        points.slice(0, third).join(""),
        points.slice(third, third * 2).join(""),
        points.slice(third * 2).join(""),
    ];
    return pieces.filter((piece) => piece !== "");
}

function wordPieces(text: string): string[] {
    const pieces = text.match(/\S+\s*|\s+/g) ?? [];
    return pieces.length === 0 ? [text] : pieces;
}

function delay(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

function tokenCount(text: string): number {
    return Math.max(1, Math.ceil([...text].length / 4));
}

function readBody(request: IncomingMessage): Promise<string> {
    return new Promise((resolve, reject) => {
        const chunks: Buffer[] = [];
        request.on("data", (chunk: Buffer) => {
            chunks.push(chunk);
        });
        request.on("end", () => {
            resolve(Buffer.concat(chunks).toString("utf8"));
        });
        request.on("error", reject);
    });
}

export async function startLlmStub(): Promise<LlmStub> {
    const externalUrl = (process.env.POPH_E2E_LLM_URL ?? "").trim();
    const model = (process.env.POPH_E2E_LLM_MODEL ?? "").trim() || DEFAULT_MODEL;
    const keyEnv = (process.env.POPH_E2E_LLM_KEY_ENV ?? "").trim() || DEFAULT_KEY_ENV;
    if (externalUrl !== "") {
        return {
            url: externalUrl.replace(/\/+$/, ""),
            model,
            keyEnv,
            keyValue: process.env[keyEnv] ?? "",
            requests: async () => [],
            reset: async () => {},
            stop: async () => {},
        };
    }
    const records: LlmRecord[] = [];
    let sequence = 0;
    let stopped = false;

    async function handleRequest(
        request: IncomingMessage,
        response: ServerResponse,
    ): Promise<void> {
        try {
            const path = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
            if (request.method === "GET" && path === "/__e2e/llm/requests") {
                sendJson(response, 200, copyRecords(records));
                return;
            }
            if (request.method === "POST" && path === "/__e2e/llm/reset") {
                records.length = 0;
                response.writeHead(204);
                response.end();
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
            let parsed: unknown;
            try {
                parsed = JSON.parse(text);
            } catch {
                sendJson(response, 400, { error: { message: "invalid JSON body" } });
                return;
            }
            const body = asRecord(parsed) ?? {};
            const messages = asList(body.messages);
            const tools = asList(body.tools);
            const requestModel =
                typeof body.model === "string" && body.model !== "" ? body.model : null;
            records.push({ model: requestModel, messages, tools });
            const pingProbe =
                body.stream === false &&
                tools.some((tool) => {
                    const fn = asRecord(tool.function);
                    return (typeof fn?.name === "string" ? fn.name : "") === "ping";
                });
            if (pingProbe) {
                sendJson(response, 200, {
                    id: `chatcmpl-probe-${records.length}`,
                    object: "chat.completion",
                    created: CREATED,
                    model: requestModel ?? model,
                    choices: [
                        {
                            index: 0,
                            message: {
                                role: "assistant",
                                content: null,
                                tool_calls: [
                                    {
                                        id: "call_ping",
                                        type: "function",
                                        function: { name: "ping", arguments: '{"text":"ok"}' },
                                    },
                                ],
                            },
                            finish_reason: "tool_calls",
                        },
                    ],
                    usage: { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 },
                });
                return;
            }
            const decision = decide({ messages, tools });
            if (decision.kind === "fail") {
                sendJson(response, decision.status, { error: { message: decision.message } });
                return;
            }
            sequence += 1;
            const base = {
                id: `chatcmpl-stub-${sequence}`,
                object: "chat.completion.chunk",
                created: CREATED,
                model: requestModel ?? model,
            };
            const promptTokens = tokenCount(JSON.stringify(messages));
            response.writeHead(200, {
                "Content-Type": "text/event-stream",
                "Cache-Control": "no-cache",
            });
            const writePayload = (payload: Record<string, unknown>): void => {
                response.write(`data: ${JSON.stringify(payload)}\n\n`);
            };
            writePayload({
                ...base,
                choices: [
                    { index: 0, delta: { role: "assistant", content: "" }, finish_reason: null },
                ],
            });
            let completionTokens: number;
            if (decision.kind === "text") {
                const pieces = decision.slow
                    ? wordPieces(decision.text)
                    : codePointSlices(decision.text, 16);
                for (const [index, piece] of pieces.entries()) {
                    if (decision.slow && index > 0) {
                        await delay(SLOW_DELAY_MS);
                    }
                    writePayload({
                        ...base,
                        choices: [{ index: 0, delta: { content: piece }, finish_reason: null }],
                    });
                }
                completionTokens = tokenCount(decision.text);
                writePayload({
                    ...base,
                    choices: [{ index: 0, delta: {}, finish_reason: "stop" }],
                    usage: {
                        prompt_tokens: promptTokens,
                        completion_tokens: completionTokens,
                        total_tokens: promptTokens + completionTokens,
                    },
                });
            } else {
                const argumentsText = JSON.stringify(decision.arguments);
                for (const [index, piece] of argumentPieces(argumentsText).entries()) {
                    const call: Record<string, unknown> =
                        index === 0
                            ? {
                                  index: 0,
                                  id: "call_0",
                                  type: "function",
                                  function: { name: decision.name, arguments: piece },
                              }
                            : { index: 0, function: { arguments: piece } };
                    writePayload({
                        ...base,
                        choices: [
                            { index: 0, delta: { tool_calls: [call] }, finish_reason: null },
                        ],
                    });
                }
                completionTokens = tokenCount(argumentsText);
                writePayload({
                    ...base,
                    choices: [{ index: 0, delta: {}, finish_reason: "tool_calls" }],
                    usage: {
                        prompt_tokens: promptTokens,
                        completion_tokens: completionTokens,
                        total_tokens: promptTokens + completionTokens,
                    },
                });
            }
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
        void handleRequest(request, response);
    });
    await new Promise<void>((resolve, reject) => {
        server.once("error", reject);
        server.listen(0, "127.0.0.1", () => {
            resolve();
        });
    });
    const address = server.address() as AddressInfo;
    return {
        url: `http://127.0.0.1:${address.port}/v1`,
        model,
        keyEnv,
        keyValue: LOCAL_KEY_VALUE,
        requests: async () => copyRecords(records),
        reset: async () => {
            records.length = 0;
        },
        stop: async () => {
            if (stopped) {
                return;
            }
            stopped = true;
            server.closeAllConnections();
            await new Promise<void>((resolve) => {
                server.close(() => {
                    resolve();
                });
            });
        },
    };
}
