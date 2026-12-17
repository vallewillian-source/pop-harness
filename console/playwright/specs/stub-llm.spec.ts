import { expect, test } from "@playwright/test";
import { startLlmStub, type LlmStub } from "../stubs/llm";

interface ToolAssembly {
    id: string;
    name: string;
    pieces: string[];
}

interface Collected {
    text: string;
    finishReason: string | null;
    usage: Record<string, unknown> | null;
    tools: ToolAssembly[];
    argumentChunks: number;
    contentChunks: number;
    sawDone: boolean;
    payloads: string[];
}

interface Exchange {
    status: number;
    contentType: string | null;
    collected: Collected;
    spanMs: number;
    raw: string;
}

let stub: LlmStub | undefined;

function requireStub(): LlmStub {
    if (!stub) {
        throw new Error("llm stub not started");
    }
    return stub;
}

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === "object" && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function collect(payloads: string[]): Collected {
    const tools: ToolAssembly[] = [];
    let text = "";
    let finishReason: string | null = null;
    let usage: Record<string, unknown> | null = null;
    let argumentChunks = 0;
    let contentChunks = 0;
    let sawDone = false;
    for (const payload of payloads) {
        if (payload === "[DONE]") {
            sawDone = true;
            continue;
        }
        const parsed = asRecord(JSON.parse(payload));
        if (!parsed) {
            continue;
        }
        const foundUsage = asRecord(parsed.usage);
        if (foundUsage) {
            usage = foundUsage;
        }
        const choices = Array.isArray(parsed.choices) ? parsed.choices : [];
        const choice = asRecord(choices[0]);
        if (!choice) {
            continue;
        }
        const delta = asRecord(choice.delta) ?? {};
        if (typeof delta.content === "string" && delta.content !== "") {
            text += delta.content;
            contentChunks += 1;
        }
        if (Array.isArray(delta.tool_calls)) {
            for (const rawCall of delta.tool_calls) {
                const call = asRecord(rawCall);
                if (!call) {
                    continue;
                }
                const index = typeof call.index === "number" ? call.index : 0;
                const entry = (tools[index] ??= { id: "", name: "", pieces: [] });
                if (typeof call.id === "string" && call.id !== "") {
                    entry.id = call.id;
                }
                const fn = asRecord(call.function) ?? {};
                if (typeof fn.name === "string" && fn.name !== "") {
                    entry.name = fn.name;
                }
                if (typeof fn.arguments === "string") {
                    entry.pieces.push(fn.arguments);
                    argumentChunks += 1;
                }
            }
        }
        if (typeof choice.finish_reason === "string") {
            finishReason = choice.finish_reason;
        }
    }
    return { text, finishReason, usage, tools, argumentChunks, contentChunks, sawDone, payloads };
}

async function readExchange(response: Response): Promise<Exchange> {
    if (!response.body) {
        throw new Error("response has no body");
    }
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let raw = "";
    let firstAt: number | null = null;
    let lastAt: number | null = null;
    const startedAt = Date.now();
    for (;;) {
        const { done, value } = await reader.read();
        if (done) {
            break;
        }
        const text = decoder.decode(value, { stream: true });
        if (text.includes("data:")) {
            const now = Date.now() - startedAt;
            firstAt ??= now;
            lastAt = now;
        }
        raw += text;
    }
    raw += decoder.decode();
    const payloads = raw
        .split("\n")
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trim());
    return {
        status: response.status,
        contentType: response.headers.get("content-type"),
        collected: collect(payloads),
        spanMs: firstAt === null || lastAt === null ? 0 : lastAt - firstAt,
        raw,
    };
}

async function postChat(messages: unknown[], tools?: unknown[]): Promise<Exchange> {
    const active = requireStub();
    const body: Record<string, unknown> = { model: active.model, stream: true, messages };
    if (tools) {
        body.tools = tools;
    }
    const response = await fetch(`${active.url}/chat/completions`, {
        method: "POST",
        headers: {
            "Content-Type": "application/json",
            Authorization: `Bearer ${active.keyValue}`,
        },
        body: JSON.stringify(body),
    });
    return readExchange(response);
}

function toolDef(name: string): Record<string, unknown> {
    return {
        type: "function",
        function: { name, description: "", parameters: { type: "object" } },
    };
}

function toolArguments(tool: ToolAssembly): Record<string, unknown> {
    return JSON.parse(tool.pieces.join("")) as Record<string, unknown>;
}

test.beforeEach(async () => {
    stub = await startLlmStub();
});

test.afterEach(async () => {
    await stub?.stop();
    stub = undefined;
});

test("stub-llm default echo answers an unmarked request", async () => {
    const active = requireStub();
    const expectedModel = (process.env.POPH_E2E_LLM_MODEL ?? "").trim() || "stub-llm";
    expect(active.model).toBe(expectedModel);
    expect(active.keyValue).not.toBe("");
    expect(active.url).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/v1$/);
    const exchange = await postChat([{ role: "user", content: "hello stub" }]);
    expect(exchange.status).toBe(200);
    expect(exchange.contentType).toContain("text/event-stream");
    expect(exchange.collected.text).toBe("Stub reply: hello stub");
    expect(exchange.collected.finishReason).toBe("stop");
    expect(exchange.collected.sawDone).toBe(true);
    expect(exchange.collected.tools).toEqual([]);
    expect(exchange.collected.contentChunks).toBeGreaterThan(1);
    const usage = exchange.collected.usage;
    expect(usage).not.toBeNull();
    expect(typeof usage?.prompt_tokens).toBe("number");
    expect(typeof usage?.completion_tokens).toBe("number");
    expect(usage?.total_tokens).toBe(
        (usage?.prompt_tokens as number) + (usage?.completion_tokens as number),
    );
    const first = asRecord(JSON.parse(exchange.collected.payloads[0] ?? ""));
    const firstChoice = asRecord((first?.choices as unknown[] | undefined)?.[0]);
    const firstDelta = asRecord(firstChoice?.delta);
    expect(firstDelta?.role).toBe("assistant");
    expect(exchange.collected.payloads.at(-1)).toBe("[DONE]");
});

test("stub-llm markdown marker streams formatted text", async () => {
    const exchange = await postChat([{ role: "user", content: "show E2E:MARKDOWN please" }]);
    expect(exchange.status).toBe(200);
    expect(exchange.collected.finishReason).toBe("stop");
    expect(exchange.collected.sawDone).toBe(true);
    expect(exchange.collected.text).toContain("# Stub markdown");
    expect(exchange.collected.text).toContain("- first item");
    expect(exchange.collected.text).toContain("**bold**");
    expect(exchange.collected.text).toContain("[the stub docs](https://example.test/docs)");
    expect(exchange.collected.text).toContain("| Name | Value |");
    expect(exchange.collected.text).toContain("| --- | --- |");
});

test("stub-llm slow marker spaces its deltas", async () => {
    const exchange = await postChat([{ role: "user", content: "E2E:SLOW" }]);
    expect(exchange.status).toBe(200);
    expect(exchange.collected.text).toBe(
        "Slow reply arriving in spaced chunks for streaming checks.",
    );
    expect(exchange.collected.contentChunks).toBeGreaterThanOrEqual(5);
    expect(exchange.spanMs).toBeGreaterThanOrEqual(400);
    expect(exchange.collected.finishReason).toBe("stop");
});

test("stub-llm fail marker answers 500", async () => {
    const exchange = await postChat([{ role: "user", content: "please E2E:FAIL now" }]);
    expect(exchange.status).toBe(500);
    expect(exchange.raw).toContain("stub failure requested by marker");
    const recorded = await requireStub().requests();
    expect(recorded).toHaveLength(1);
    expect(recorded[0]?.messages[0]?.content).toContain("E2E:FAIL");
});

test("stub-llm kb marker calls the tool in chunks then answers from its result", async () => {
    const tools = [toolDef("consultar_base")];
    const first = await postChat(
        [{ role: "user", content: "E2E:KB refund policy" }],
        tools,
    );
    expect(first.status).toBe(200);
    expect(first.collected.finishReason).toBe("tool_calls");
    expect(first.collected.sawDone).toBe(true);
    expect(first.collected.tools).toHaveLength(1);
    expect(first.collected.tools[0]?.name).toBe("consultar_base");
    expect(first.collected.tools[0]?.id).toBe("call_0");
    expect(first.collected.argumentChunks).toBeGreaterThanOrEqual(3);
    expect(toolArguments(first.collected.tools[0] as ToolAssembly)).toEqual({
        ["consulta"]: "refund policy",
    });
    expect(first.collected.usage).not.toBeNull();
    const second = await postChat(
        [
            { role: "user", content: "E2E:KB refund policy" },
            {
                role: "assistant",
                content: null,
                tool_calls: [
                    {
                        id: "call_0",
                        type: "function",
                        function: { name: "consultar_base", arguments: "{}" },
                    },
                ],
            },
            {
                role: "tool",
                tool_call_id: "call_0",
                content: "Refunds are available within 30 days.\nShipping takes two days.",
            },
        ],
        tools,
    );
    expect(second.status).toBe(200);
    expect(second.collected.finishReason).toBe("stop");
    expect(second.collected.tools).toEqual([]);
    expect(second.collected.text).toContain("Refunds are available within 30 days.");
});

test("stub-llm product marker searches the catalog", async () => {
    const exchange = await postChat(
        [{ role: "user", content: "E2E:PRODUCT blue widget" }],
        [toolDef("buscar_produto")],
    );
    expect(exchange.collected.finishReason).toBe("tool_calls");
    expect(exchange.collected.tools[0]?.name).toBe("buscar_produto");
    expect(toolArguments(exchange.collected.tools[0] as ToolAssembly)).toEqual({
        ["termo"]: "blue widget",
    });
});

test("stub-llm send file marker sends the file", async () => {
    const exchange = await postChat(
        [{ role: "user", content: "E2E:SEND_FILE file-123" }],
        [toolDef("enviar_arquivo")],
    );
    expect(exchange.collected.finishReason).toBe("tool_calls");
    expect(exchange.collected.tools[0]?.name).toBe("enviar_arquivo");
    expect(toolArguments(exchange.collected.tools[0] as ToolAssembly)).toEqual({
        id: "file-123",
    });
});

test("stub-llm transfer marker hands over with the reason", async () => {
    const tools = [toolDef("transferir")];
    const first = await postChat(
        [{ role: "user", content: "E2E:TRANSFER customer asked for a person" }],
        tools,
    );
    expect(first.collected.finishReason).toBe("tool_calls");
    expect(first.collected.tools[0]?.name).toBe("transferir");
    expect(toolArguments(first.collected.tools[0] as ToolAssembly)).toEqual({
        reason: "customer asked for a person",
    });
    const second = await postChat(
        [{ role: "user", content: "E2E:TRANSFER" }],
        tools,
    );
    expect(toolArguments(second.collected.tools[0] as ToolAssembly)).toEqual({});
});

test("stub-llm bot read marker reads the screen then answers markdown", async () => {
    const tools = [toolDef("ui_act"), toolDef("ui_read")];
    const portrait = [
        '@screen agents.instructions scope="agent:bia" (lvl write)',
        'f name text "Name" ="Bia" (3c)',
        'c save commit "Save instructions" risk=R1',
    ].join("\n");
    const first = await postChat(
        [
            { role: "system", content: portrait },
            { role: "user", content: "E2E:BOT_READ" },
        ],
        tools,
    );
    expect(first.collected.finishReason).toBe("tool_calls");
    expect(first.collected.tools[0]?.name).toBe("ui_read");
    expect(toolArguments(first.collected.tools[0] as ToolAssembly)).toEqual({
        screen: true,
    });
    const second = await postChat(
        [
            { role: "system", content: portrait },
            { role: "user", content: "E2E:BOT_READ" },
            {
                role: "assistant",
                content: null,
                tool_calls: [
                    {
                        id: "call_0",
                        type: "function",
                        function: { name: "ui_read", arguments: "{}" },
                    },
                ],
            },
            { role: "tool", tool_call_id: "call_0", content: portrait },
        ],
        tools,
    );
    expect(second.collected.finishReason).toBe("stop");
    expect(second.collected.text.startsWith("# ")).toBe(true);
    expect(second.collected.text).toContain("@screen agents.instructions");
});

test("stub-llm bot fill marker fills and clicks the portrait commit", async () => {
    const tools = [toolDef("ui_act"), toolDef("ui_read")];
    const portrait = [
        '@screen agents.instructions scope="agent:bia" (lvl write)',
        'f name text "Name" ="Bia" (3c)',
        'f greeting text "Greeting" ="" (0c)',
        'c save commit "Save instructions" risk=R1',
    ].join("\n");
    const first = await postChat(
        [
            { role: "system", content: portrait },
            { role: "user", content: "E2E:BOT_FILL name Beatriz" },
        ],
        tools,
    );
    expect(first.collected.tools[0]?.name).toBe("ui_act");
    expect(toolArguments(first.collected.tools[0] as ToolAssembly)).toEqual({
        actions: [
            { type: "fill", id: "name", value: "Beatriz" },
            { type: "click", id: "save" },
        ],
    });
    const second = await postChat(
        [
            { role: "system", content: portrait },
            { role: "user", content: "E2E:BOT_FILL greeting Hello there team" },
        ],
        tools,
    );
    expect(toolArguments(second.collected.tools[0] as ToolAssembly)).toEqual({
        actions: [
            { type: "fill", id: "greeting", value: "Hello there team" },
            { type: "click", id: "save" },
        ],
    });
    const barePortrait = [
        '@screen agents.instructions (lvl write)',
        'f name text "Name" ="Bia" (3c)',
    ].join("\n");
    const third = await postChat(
        [
            { role: "system", content: barePortrait },
            { role: "user", content: "E2E:BOT_FILL name Beatriz" },
        ],
        tools,
    );
    expect(toolArguments(third.collected.tools[0] as ToolAssembly)).toEqual({
        actions: [{ type: "fill", id: "name", value: "Beatriz" }],
    });
});

test("stub-llm tool result without a marker still gets a final answer", async () => {
    const exchange = await postChat(
        [
            { role: "user", content: "find a widget" },
            {
                role: "assistant",
                content: null,
                tool_calls: [
                    {
                        id: "call_0",
                        type: "function",
                        function: { name: "buscar_produto", arguments: "{}" },
                    },
                ],
            },
            { role: "tool", tool_call_id: "call_0", content: "Blue widget, price 10." },
        ],
        [toolDef("buscar_produto")],
    );
    expect(exchange.collected.finishReason).toBe("stop");
    expect(exchange.collected.tools).toEqual([]);
    expect(exchange.collected.text).toBe("Based on the tool result: Blue widget, price 10.");
});

test("stub-llm control routes list and reset requests", async () => {
    const active = requireStub();
    await postChat([{ role: "user", content: "count me" }]);
    const listed = await fetch(new URL("/__e2e/llm/requests", active.url));
    expect(listed.status).toBe(200);
    const records = (await listed.json()) as Record<string, unknown>[];
    expect(records).toHaveLength(1);
    expect(JSON.stringify(records)).toContain("count me");
    expect(await active.requests()).toHaveLength(1);
    const reset = await fetch(new URL("/__e2e/llm/reset", active.url), { method: "POST" });
    expect(reset.status).toBe(204);
    expect(await active.requests()).toEqual([]);
    const afterReset = await fetch(new URL("/__e2e/llm/requests", active.url));
    expect(await afterReset.json()).toEqual([]);
    const missing = await fetch(new URL("/nope", active.url));
    expect(missing.status).toBe(404);
});

test("stub-llm env override points at an external LLM", async () => {
    const keys = [
        "POPH_E2E_LLM_URL",
        "POPH_E2E_LLM_MODEL",
        "POPH_E2E_LLM_KEY_ENV",
        "POPH_E2E_TEST_REAL_KEY",
    ];
    const saved = new Map<string, string | undefined>();
    for (const key of keys) {
        saved.set(key, process.env[key]);
    }
    try {
        process.env.POPH_E2E_LLM_URL = "https://llm.example.test/v1/";
        process.env.POPH_E2E_LLM_MODEL = "real-model";
        process.env.POPH_E2E_LLM_KEY_ENV = "POPH_E2E_TEST_REAL_KEY";
        process.env.POPH_E2E_TEST_REAL_KEY = "real-test-key";
        const external = await startLlmStub();
        try {
            expect(external.url).toBe("https://llm.example.test/v1");
            expect(external.model).toBe("real-model");
            expect(external.keyEnv).toBe("POPH_E2E_TEST_REAL_KEY");
            expect(external.keyValue).toBe("real-test-key");
            expect(await external.requests()).toEqual([]);
            await external.reset();
        } finally {
            await external.stop();
        }
    } finally {
        for (const key of keys) {
            const value = saved.get(key);
            if (value === undefined) {
                delete process.env[key];
            } else {
                process.env[key] = value;
            }
        }
    }
});
