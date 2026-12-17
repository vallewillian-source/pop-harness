
import { describe, expect, it } from "vitest";
import {
    countTools,
    turnDuration,
    formatConfidence,
    formatToolContent,
    formatCostMicros,
    formatMargin,
    formatToolDuration,
    formatMs,
    formatTokens,
    phraseForStateWithoutResponse,
    interleaveTurns,
    readToolCalls,
    readTurnTools,
    readTurnJev,
    readTurnRetrieved,
    readTurnTimings,
    originLabel,
    turnStateLabel,
    endReasonLabel,
    refusalReasonLabel,
    gateTitle,
} from "./turnWhy";

const JEV_REAL = {
    "call": {
        "questions": 2,
        "decided_by_cache": 1,
        ms: 310,
        tokens: 480,
        usage: { "entry": 400, output: 80, total: 480, "informed": true },
        "failure": null,
    },
    "decisions": [
        {
            gate: "g3",
            "choice": "base",
            "origin": "jev",
            "confidence": 0.92,
            "margin": 0.61,
            reason: null,
            ms: 310,
            tokens: 240,
            "jev_choice": "base",
        },
        {
            gate: "g1",
            "choice": "continuar_agente",
            "origin": "fallback",
            "confidence": 0,
            "margin": 0,
            reason: "the Jev did not answer in time",
            ms: 0,
            tokens: 0,
        },
    ],
};

describe("readTurnJev", () => {
    it("reads the call, the decisions and the Jev choice, inventing nothing that did not come", () => {
        const jev = readTurnJev(JEV_REAL);

        expect(jev?.["call"]).toEqual({
            "questions": 2,
            "decidedByCache": 1,
            ms: 310,
            tokens: 480,
            "input": 400,
            output: 80,
            total: 480,
            "failure": null,
        });
        expect(jev?.["decisions"]).toHaveLength(2);
        expect(jev?.["decisions"][0]).toEqual({
            gate: "g3",
            "choice": "base",
            "jevChoice": "base",
            "origin": "jev",
            "confidence": 0.92,
            "margin": 0.61,
            reason: null,
            ms: 310,
            tokens: 240,
        });
        expect(jev?.["decisions"][1]?.["jevChoice"]).toBeNull();
        expect(jev?.["decisions"][1]?.reason).toBe("the Jev did not answer in time");
        expect(jev?.["review"]).toBeNull();
    });

    it("with no Jev record, returns null (no gate decided)", () => {
        expect(readTurnJev(null)).toBeNull();
        expect(readTurnJev(undefined)).toBeNull();
        expect(readTurnJev({})).toBeNull();
        expect(readTurnJev({ "decisions": [] })).toBeNull();
    });

    it("reads the G6 review when it exists", () => {
        const jev = readTurnJev({
            ...JEV_REAL,
            "revision": {
                gate: "g6",
                "choice": "revisar_tom",
                "confidence": 0.81,
                regenerou: true,
                "second_choice": "aprovada",
                "response_safe": false,
            },
        });

        expect(jev?.["review"]).toEqual({
            "choice": "revisar_tom",
            "confidence": 0.81,
            regenerou: true,
            "secondChoice": "aprovada",
            "responseSafe": false,
        });
    });

    it("a wrongly typed field becomes not recorded, and the call failure shows up", () => {
        const jev = readTurnJev({
            "call": { "questions": "dois", ms: null, "failure": "8 s deadline exceeded", usage: "x" },
            "decisions": [{ gate: "g5", "confidence": "alta", "choice": 7 }, "lixo", null],
        });

        expect(jev?.["call"]?.["questions"]).toBeNull();
        expect(jev?.["call"]?.ms).toBeNull();
        expect(jev?.["call"]?.["input"]).toBeNull();
        expect(jev?.["call"]?.["failure"]).toBe("8 s deadline exceeded");
        expect(jev?.["decisions"]).toHaveLength(1);
        expect(jev?.["decisions"][0]?.["confidence"]).toBeNull();
        expect(jev?.["decisions"][0]?.["choice"]).toBeNull();
    });
});

describe("readTurnRetrieved", () => {
    it("separates excerpts and products by type and keeps the excerpt source", () => {
        const retrieved = readTurnRetrieved([
            {
                kind: "passage",
                item: "item-1",
                "title": "Delivery deadline",
                "group": "Logistics",
                text: "We deliver within 5 business days.",
                "similarity": 0.83,
                "relevance": 0.0163,
            },
            {
                kind: "product",
                "product": "prod-1",
                name: "Pest control",
                "price_cents": 45000,
                "price_text": "R$ 450,00 per visit",
                "unit": "per visit",
                "conditions": "Up to 50 m²",
            },
        ]);

        expect(retrieved["excerpts"]).toEqual([
            {
                item: "item-1",
                "title": "Delivery deadline",
                "group": "Logistics",
                text: "We deliver within 5 business days.",
                "similarity": 0.83,
                "relevance": 0.0163,
            },
        ]);
        expect(retrieved["products"]).toEqual([
            {
                "product": "prod-1",
                name: "Pest control",
                "priceText": "R$ 450,00 per visit",
                "priceCents": 45000,
                "unit": "per visit",
                "conditions": "Up to 50 m²",
            },
        ]);
    });

    it("reads the backend passage keys (titulo/grupo/similaridade/relevancia)", () => {
        const retrieved = readTurnRetrieved([
            {
                kind: "passage",
                item: "item-9",
                "titulo": "Delivery deadline",
                "grupo": "Logistics",
                text: "We deliver within 5 business days.",
                "similaridade": 0.77,
                "relevancia": 0.0123,
            },
        ]);
        expect(retrieved.excerpts).toEqual([
            {
                item: "item-9",
                "title": "Delivery deadline",
                "group": "Logistics",
                text: "We deliver within 5 business days.",
                "similarity": 0.77,
                "relevance": 0.0123,
            },
        ]);
    });

    it("omits passages without any title instead of placeholder excerpts", () => {
        const retrieved = readTurnRetrieved([
            {
                kind: "passage",
                item: "item-10",
                text: "Untitled under any key.",
            },
            {
                kind: "passage",
                item: "item-11",
                "titulo": "Titled passage",
                "grupo": "General",
                text: "Identified.",
            },
        ]);
        expect(retrieved.excerpts).toHaveLength(1);
        expect(retrieved.excerpts[0]?.["title"]).toBe("Titled passage");
    });

    it("with no use at all, or with an unexpected shape, returns empty lists", () => {
        expect(readTurnRetrieved([])).toEqual({ "excerpts": [], "products": [] });
        expect(readTurnRetrieved(null)).toEqual({ "excerpts": [], "products": [] });
        expect(readTurnRetrieved({ "passages": [] })).toEqual({ "excerpts": [], "products": [] });
        expect(readTurnRetrieved(["loose text", 3])).toEqual({ "excerpts": [], "products": [] });
    });
});

describe("tools and timings", () => {
    it("tools come only as names; the count follows the order of the first call", () => {
        const names = readTurnTools(["consultar_base", "buscar_produto", "consultar_base"]);
        expect(names).toEqual(["consultar_base", "buscar_produto", "consultar_base"]);
        expect(countTools(names)).toEqual([
            { name: "consultar_base", "times": 2 },
            { name: "buscar_produto", "times": 1 },
        ]);
        expect(readTurnTools(null)).toEqual([]);
    });

    it("reads the timings per step and the end reason", () => {
        expect(
            readTurnTimings({
                "queue_ms": 3,
                "assembly_ms": 40,
                "first_text_ms": 480,
                total_ms: 920,
                "tool_rounds": 1,
                model: "gemini-3.8-flash-tiered",
                end_reason: "completed",
            }),
        ).toEqual({
            "queueMs": 3,
            "buildMs": 40,
            "firstTextMs": 480,
            totalMs: 920,
            "roundsTool": 1,
            model: "gemini-3.8-flash-tiered",
            "reasonEnd": "completed",
        });
        expect(readTurnTimings(null)).toBeNull();
    });

    it("duration: the total measured by the turn; without it, start and end; while running, nothing", () => {
        expect(turnDuration(1000, 1500, { "queueMs": null, "buildMs": null, "firstTextMs": null, totalMs: 920, "roundsTool": null, model: null, "reasonEnd": null })).toBe(920);
        expect(turnDuration(1000, 1500, null)).toBe(500);
        expect(turnDuration(1000, null, null)).toBeNull();
    });
});

describe("labels and formatting", () => {
    it("translates the origin and the end reason, and invents nothing when they are missing", () => {
        expect(originLabel("cache")).toBe("Reused from cache (no Jev call)");
        expect(originLabel("fallback")).toBe("The gate default applied; the Jev answer was not used");
        expect(originLabel("algo_novo")).toBe("not recorded");
        expect(endReasonLabel("token_limit")).toBe("Stopped at the output token limit");
        expect(endReasonLabel("unknown_reason")).toBe("unknown_reason");
        expect(endReasonLabel(null)).toBe("not recorded");
    });

    it("gate uses the Model and Jev tab title; an unknown id shows raw", () => {
        expect(gateTitle("g1")).toBe("G1 · Hand off to human now?");
        expect(gateTitle("g9")).toBe("G9");
    });

    it("a cost with no value says it was not recorded; with a value, it states the unit without converting", () => {
        expect(formatCostMicros(null)).toBe("not calculated in this turn (the turn does not record the cost yet)");
        expect(formatCostMicros(0)).toBe("not calculated in this turn (the turn does not record the cost yet)");
        expect(formatCostMicros(1820)).toBe("1,820 currency micros (the API does not report the currency)");
    });

    it("milliseconds in en-US and the phrase for a turn with no response", () => {
        expect(formatMs(null)).toBe("not recorded");
        expect(formatMs(1234)).toBe("1,234 ms");
        expect(phraseForStateWithoutResponse("failed")).toBe("The turn failed before the AI sent a response.");
        expect(phraseForStateWithoutResponse("running")).toBe("The turn is still in progress.");
    });
});

describe("interleaveTurns", () => {
    it("places the turn with no response between the messages where it happened", () => {
        const messages = [
            { id: "m1", created_at: 100 },
            { id: "m2", created_at: 400 },
            { id: "m3", created_at: 900 },
        ];
        const turns = [
            { id: "t1", started_at: 150 },
            { id: "t2", started_at: 500 },
        ];

        const items = interleaveTurns(messages, turns).map((item) =>
            item.kind === "message" ? item.message.id : item.turn.id,
        );

        expect(items).toEqual(["m1", "t1", "m2", "t2", "m3"]);
    });

    it("a turn that started after the last message goes to the end; with no messages, turns only", () => {
        expect(
            interleaveTurns([{ id: "m1", created_at: 100 }], [{ id: "t9", started_at: 999 }]).map((item) =>
                item.kind === "message" ? item.message.id : item.turn.id,
            ),
        ).toEqual(["m1", "t9"]);
        expect(interleaveTurns([], [{ id: "t1", started_at: 1 }]).map((item) => item.kind)).toEqual(["turn"]);
    });
});

describe("tool calls (HR-47c)", () => {
    it("reads the calls in round and call order, with state and reason", () => {
        const readCalls = readToolCalls([
            { name: "cart_add_item", "round": 1, order: 3, state: "refused", reason: "not_enabled", "duration_ms": 0, "arguments": "{}", result: "error" },
            { name: "enviar_arquivo", "round": 0, order: 2, state: "executed", reason: null, "duration_ms": 7, "arguments": "{}", result: "ok" },
            { name: "buscar_produto", "round": 0, order: 1, state: "executed", reason: null, "duration_ms": 3, "arguments": "{}", result: "ok" },
        ]);
        expect(readCalls.map((c) => c.name)).toEqual(["buscar_produto", "enviar_arquivo", "cart_add_item"]);
        expect(readCalls[2]).toMatchObject({ state: "refused", reason: "not_enabled", "durationMs": 0 });
        expect(readCalls[0]).toMatchObject({ state: "executed", reason: null, "durationMs": 3 });
    });

    it("an old, absent, null or differently shaped turn becomes an empty list, with no error", () => {
        expect(readToolCalls(undefined)).toEqual([]);
        expect(readToolCalls(null)).toEqual([]);
        expect(readToolCalls({ "names": ["x"] })).toEqual([]);
        expect(readToolCalls([null, 3, "text", { "no_name": true }])).toEqual([]);
    });

    it("an unknown state becomes neither executed nor refused; the reason only exists when refused", () => {
        const readCalls = readToolCalls([
            { name: "x", state: "maybe", reason: "not_enabled", "arguments": "a", result: "b" },
        ]);
        expect(readCalls).toEqual([
            expect.objectContaining({
                state: "not_recorded",
                reason: null,
                round: null,
                "durationMs": null,
            }),
        ]);

        const executed = readToolCalls([{ name: "y", state: "executed", reason: "not_enabled" }]);
        expect(executed).toEqual([expect.objectContaining({ state: "executed", reason: null })]);
    });

    it("unreadable fields become null, never an invented number or text", () => {
        const readCalls = readToolCalls([
            { name: "z", state: "executed", "round": "1", "duration_ms": "9", "arguments": "  ", result: 4 },
        ]);
        expect(readCalls).toEqual([
            expect.objectContaining({ round: null, "durationMs": null, arguments: null, result: null }),
        ]);
    });

    it("every refusal reason has a text, and an unknown reason shows as it came", () => {
        expect(refusalReasonLabel("not_enabled")).toBe("tool not enabled for this assistant");
        expect(refusalReasonLabel("unknown")).toBe("unknown tool (the name does not exist in the system)");
        expect(refusalReasonLabel("argument_invalid")).toBe("invalid argument");
        expect(refusalReasonLabel("execution_error")).toBe("tool execution failed");
        expect(refusalReasonLabel("call_limit")).toBe("tool call limit for this message exceeded");
        expect(refusalReasonLabel("outside_turn")).toBe("out of this turn's scope");
        expect(refusalReasonLabel(null)).toBe("reason not recorded");
        expect(refusalReasonLabel("new_reason")).toBe("new_reason");
    });

    it("a zero duration is less than 1 ms, and absence is not recorded", () => {
        expect(formatToolDuration(0)).toBe("less than 1 ms");
        expect(formatToolDuration(null)).toBe("not recorded");
        expect(formatToolDuration(42)).toBe(formatMs(42));
    });
});

describe("formatToolContent (HR-49b)", () => {
    it("indents a JSON object and list with 2 spaces, changing no value", () => {
        expect(formatToolContent('{"a":1,"b":[2,3],"c":{"d":"e:f, g"}}')).toBe(
            '{\n  "a": 1,\n  "b": [\n    2,\n    3\n  ],\n  "c": {\n    "d": "e:f, g"\n  }\n}',
        );
        expect(formatToolContent('[{"x":null,"y":true}]')).toBe('[\n  {\n    "x": null,\n    "y": true\n  }\n]');
    });

    it("keeps empties and decimal numbers as they were stored", () => {
        expect(formatToolContent('{"empty":{},"list":[],"price":10.50,"neg":-0.0}')).toBe(
            '{\n  "empty": {},\n  "list": [],\n  "price": 10.50,\n  "neg": -0.0\n}',
        );
    });

    it("leaves alone text with escapes or punctuation inside quotes", () => {
        const text = '{"phrase":"quotes \\"x\\", key: [value]"}';
        const output = formatToolContent(text);
        expect(output).toBe('{\n  "phrase": "quotes \\"x\\", key: [value]"\n}');
        expect(JSON.parse(output)).toEqual(JSON.parse(text));
    });

    it("truncated text, free text and broken JSON come out as they came", () => {
        for (const text of [
            '{"consulta":"abc…[cortado]',
            "File queued for sending.",
            "[not closed",
            '{"ok":true}…[cortado]',
            "",
            "42",
            '"just a text"',
        ]) {
            expect(formatToolContent(text)).toBe(text);
        }
    });

    it("a number with 16 or more digits comes out as it came, to keep precision", () => {
        const text = '{"id":12345678901234567890}';
        expect(formatToolContent(text)).toBe(text);
    });

    it("preserves every non-space character, in order", () => {
        const text = '{"a":[1,{"b":"c d"}],"e":"f\\ng"}';
        const withoutSpaces = (value: string) => value.replace(/\s+/g, "");
        expect(withoutSpaces(formatToolContent(text))).toBe(withoutSpaces(text));
    });
});


describe("state, origin and end labels", () => {
    it("state, origin and end labels come from the catalogue", () => {
        expect(turnStateLabel("done")).toBe("Done");
        expect(turnStateLabel("failed")).toBe("Failed");
        expect(turnStateLabel("skipped")).toBe("Did not answer");
        expect(turnStateLabel("running")).toBe("In progress");
        expect(originLabel("jev")).toBe("Answered by Jev");
        expect(originLabel("cache")).toBe("Reused from cache (no Jev call)");
        expect(originLabel(null)).toBe("not recorded");
        expect(endReasonLabel("completed")).toBe("Complete response");
        expect(endReasonLabel("token_limit")).toBe("Stopped at the output token limit");
        expect(phraseForStateWithoutResponse("failed")).toBe("The turn failed before the AI sent a response.");
        expect(phraseForStateWithoutResponse(null as unknown as string)).toBe("No response was sent in this turn.");
    });

    it("refusal reasons and tool durations", () => {
        expect(refusalReasonLabel("not_enabled")).toBe("tool not enabled for this assistant");
        expect(refusalReasonLabel("argument_invalid")).toBe("invalid argument");
        expect(refusalReasonLabel(null)).toBe("reason not recorded");
        expect(formatToolDuration(null)).toBe("not recorded");
        expect(formatToolDuration(0)).toBe("less than 1 ms");
    });

    it("numbers, milliseconds, tokens and cost follow the locale format", () => {
        expect(formatMs(1234)).toBe("1,234 ms");
        expect(formatTokens(1234)).toBe("1,234 tokens");
        expect(formatCostMicros(1820)).toBe("1,820 currency micros (the API does not report the currency)");
        expect(formatCostMicros(0)).toBe(
            "not calculated in this turn (the turn does not record the cost yet)",
        );
        expect(formatConfidence(0.92)).toBe("92%");
        expect(formatConfidence(null)).toBe("not recorded");
        expect(formatMargin(0.61)).toBe("61.0%");
    });

    it("the product fallback name changes with the locale; untitled passages are omitted", () => {
        const retrieved = readTurnRetrieved([
            { kind: "product", "product": "p1", "price_cents": null },
            { kind: "passage", item: "i1" },
        ]);
        expect(retrieved["products"][0]?.name).toBe("Product without a name");
        expect(retrieved["excerpts"]).toEqual([]);
    });
});
