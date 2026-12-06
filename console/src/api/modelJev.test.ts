
import { describe, expect, it } from "vitest";
import {
    FACTORY_DEFAULTS,
    gateEffect,
    agentJev,
    agentModel,
    jevChange,
    modelChanges,
    validateModel,
    type TextModel,
    type JevValues,
} from "./modelJev";
import type { Agent } from "./agents";

const FULL_JEV = {
    active: true,
    "farewell": "Goodbye, it was a pleasure!",
    "handoff_situations": ["customer asks for a second copy"],
    "response_safe": "I will confirm that and get back to you.",
    "g7_action": "responder_padrao",
    "g7_response": "I cannot help with that.",
    "unknown_key": { nested: [1, 2, 3] },
    gates: { g6: true, "gates_key": "stays" },
    g1: true,
};

function valuesOf(jev: Record<string, unknown>): JevValues {
    return agentJev(jev);
}

describe("gate reading (same precedence as the engine)", () => {
    it("a value nested in gates beats the root one; absent = inherit", () => {
        const values = agentJev({ g1: false, gates: { g1: true } });
        expect(values.gates.g1).toBe("enabled");
        expect(values.gates.g3).toBe("inherit");
    });

    it("a value only in the root counts, and a non-boolean is ignored", () => {
        const values = agentJev({ g4: true, g5: "yes" });
        expect(values.gates.g4).toBe("enabled");
        expect(values.gates.g5).toBe("inherit");
    });

    it("active: false becomes a disabled switch; an absent active does not", () => {
        expect(agentJev({ active: false })["jevOff"]).toBe(true);
        expect(agentJev({ active: true })["jevOff"]).toBe(false);
        expect(agentJev(undefined)["jevOff"]).toBe(false);
    });

    it("effect today: inherit uses the factory default; the switch beats everything", () => {
        expect(gateEffect(agentJev({}), "g3")).toBe(FACTORY_DEFAULTS.g3);
        expect(gateEffect(agentJev({}), "g1")).toBe(false);
        expect(gateEffect(agentJev({ active: false, gates: { g3: true } }), "g3")).toBe(false);
    });
});

describe("jevChange: preserves what the screen does not edit", () => {
    it("turning a gate on touches no other key", () => {
        const base = valuesOf(FULL_JEV);
        const draft = structuredClone(base);
        draft.gates.g4 = "enabled";

        const text = jevChange(FULL_JEV, base, draft)!;
        const updated = JSON.parse(text);

        expect(updated["farewell"]).toBe(FULL_JEV["farewell"]);
        expect(updated["handoff_situations"]).toEqual(FULL_JEV["handoff_situations"]);
        expect(updated["response_safe"]).toBe(FULL_JEV["response_safe"]);
        expect(updated["g7_action"]).toBe("responder_padrao");
        expect(updated["g7_response"]).toBe("I cannot help with that.");
        expect(updated["unknown_key"]).toEqual({ nested: [1, 2, 3] });
        expect(updated.gates).toEqual({ g6: true, "gates_key": "stays", g4: true });
        expect(updated.active).toBe(true);
    });

    it("a gate that changes leaves the root, so it does not apply again behind the screen", () => {
        const base = valuesOf(FULL_JEV);
        const draft = structuredClone(base);
        draft.gates.g1 = "inherit";

        const updated = JSON.parse(jevChange(FULL_JEV, base, draft)!);
        expect(updated).not.toHaveProperty("g1");
        expect(updated.gates).toEqual({ g6: true, "gates_key": "stays" });
    });

    it("empty gates after the change leave jev_json, without deleting other keys", () => {
        const jev = { "farewell": "Bye", gates: { g6: true } };
        const base = valuesOf(jev);
        const draft = structuredClone(base);
        draft.gates.g6 = "inherit";

        const updated = JSON.parse(jevChange(jev, base, draft)!);
        expect(updated).toEqual({ "farewell": "Bye" });
    });

    it("active switch: false turned on and off, without losing the rest", () => {
        const base = valuesOf({ "farewell": "Bye" });
        const enabled = structuredClone(base);
        enabled["jevOff"] = true;
        expect(JSON.parse(jevChange({ "farewell": "Bye" }, base, enabled)!)).toEqual({
            "farewell": "Bye",
            active: false,
        });

        const jevOffCopy = structuredClone(enabled);
        jevOffCopy["jevOff"] = false;
        expect(
            JSON.parse(jevChange({ "farewell": "Bye", active: false }, enabled, jevOffCopy)!),
        ).toEqual({ "farewell": "Bye" });
    });

    it("with no gate or switch change, there is no jev_json to send", () => {
        const base = valuesOf(FULL_JEV);
        expect(jevChange(FULL_JEV, base, structuredClone(base))).toBeUndefined();
    });

    it("uses the current (re-read) jev, not what the screen had: another change from whoever saved first stays", () => {
        const base = valuesOf({ gates: { g6: true } });
        const draft = structuredClone(base);
        draft.gates.g4 = "enabled";
        const current = { gates: { g6: true }, "farewell": "New goodbye", g7: true };

        const updated = JSON.parse(jevChange(current, base, draft)!);
        expect(updated["farewell"]).toBe("New goodbye");
        expect(updated.g7).toBe(true);
        expect(updated.gates).toEqual({ g6: true, g4: true });
    });

    it("does not break when gates in the current jev is not an object", () => {
        const jev = { gates: "strange text" } as unknown as Record<string, unknown>;
        const base = valuesOf({});
        const draft = structuredClone(base);
        draft.gates.g3 = "disabled";
        const updated = JSON.parse(jevChange(jev, base, draft)!);
        expect(updated.gates).toEqual({ g3: false });
    });
});

describe("model and RAG: validation and PATCH body", () => {
    const base: TextModel = {
        provider: "antigravity2api",
        model: "gemini-3.8-flash-tiered",
        temperature: "",
        max_output_tokens: "",
        max_context_tokens: "64000",
        grouping_window_ms: "2000",
        max_tool_rounds: "4",
        max_tool_calls: "10",
        rag_top_k: "3",
        rag_min_score: "0",
    };

    it("valid values pass with no error", () => {
        expect(validateModel(base, base)).toEqual({});
    });

    it("a window above 8000 ms and a top-k outside 1–50 are refused on the screen", () => {
        const errors = validateModel({ ...base, grouping_window_ms: "9000", rag_top_k: "51" }, base);
        expect(errors.grouping_window_ms).toContain("8000");
        expect(errors.rag_top_k).toContain("50");
    });

    it("database ranges: context minimum 1000; rounds 0–20; tools 0–100", () => {
        expect(validateModel({ ...base, max_context_tokens: "999" }, base).max_context_tokens).toContain("1000");
        expect(validateModel({ ...base, max_context_tokens: "1000" }, base)).toEqual({});
        expect(validateModel({ ...base, max_tool_rounds: "0" }, base)).toEqual({});
        expect(validateModel({ ...base, max_tool_rounds: "21" }, base).max_tool_rounds).toContain("20");
        expect(validateModel({ ...base, max_tool_calls: "101" }, base).max_tool_calls).toContain("100");
    });

    it("a cut-off outside 0–1 and a temperature outside 0–2 are refused; a decimal comma works", () => {
        expect(validateModel({ ...base, rag_min_score: "1,5" }, base).rag_min_score).toBeDefined();
        expect(validateModel({ ...base, temperature: "2,1" }, base).temperature).toBeDefined();
        expect(validateModel({ ...base, temperature: "0,7" }, base)).toEqual({});
    });

    it("a temperature or max output already set cannot go back to empty from the screen", () => {
        const withValue = { ...base, temperature: "0.7", max_output_tokens: "2000" };
        const removed = { ...withValue, temperature: "", max_output_tokens: "" };
        const errors = validateModel(removed, withValue);
        expect(errors.temperature).toContain("cannot revert");
        expect(errors.max_output_tokens).toContain("cannot revert");
    });

    it("the save sends only the fields that changed, with numbers converted", () => {
        const text = { ...base, rag_top_k: "5", rag_min_score: "0,35" };
        expect(modelChanges(base, text)).toEqual({ rag_top_k: 5, rag_min_score: 0.35 });
    });

    it("agentModel shows null fields as empty (inherits the default)", () => {
        const agent = {
            provider: "antigravity2api",
            model: "m",
            temperature: null,
            max_output_tokens: null,
            max_context_tokens: 64000,
            grouping_window_ms: 2000,
            max_tool_rounds: 4,
            max_tool_calls_per_message: 10,
            rag_top_k: 3,
            rag_min_score: 0,
        } as unknown as Agent;
        const model = agentModel(agent);
        expect(model.temperature).toBe("");
        expect(model.max_tool_calls).toBe("10");
    });

    it("emits the validation messages", () => {
        const errors = validateModel({ ...base, provider: "", grouping_window_ms: "9000" }, base);
        expect(errors.provider).toBe("enter the provider");
        expect(errors.grouping_window_ms).toBe("use a number from 0 to 8000 ms");
    });
});
