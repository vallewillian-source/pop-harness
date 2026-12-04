import {
    type GateState,
    type IdGate,
    type TextModel,
} from "../../../api/modelJev";

export type PresetId = "balanced" | "conservative" | "custom";
export type NamedPresetId = Exclude<PresetId, "custom">;

export const MODEL_PRESETS: Record<NamedPresetId, Partial<TextModel>> = {
    balanced: {
        temperature: "0.3",
        max_output_tokens: "1024",
        max_context_tokens: "16384",
        grouping_window_ms: "1500",
        max_tool_rounds: "4",
        max_tool_calls: "3",
        rag_top_k: "6",
        rag_min_score: "0.35",
    },
    conservative: {
        temperature: "0.1",
        max_output_tokens: "512",
        max_context_tokens: "8192",
        grouping_window_ms: "2000",
        max_tool_rounds: "2",
        max_tool_calls: "2",
        rag_top_k: "4",
        rag_min_score: "0.5",
    },
};

const FACTORY_GATES: Record<IdGate, GateState> = {
    g1: "inherit",
    g2: "inherit",
    g3: "inherit",
    g4: "inherit",
    g5: "inherit",
    g6: "inherit",
    g7: "inherit",
    g8: "inherit",
};

function sameNumber(a: string, b: string): boolean {
    const left = Number(a.trim().replace(",", "."));
    const right = Number(b.trim().replace(",", "."));
    if (Number.isFinite(left) && Number.isFinite(right)) return left === right;
    return a.trim() === b.trim();
}

function matchesModel(model: TextModel, preset: Partial<TextModel>): boolean {
    return (Object.keys(preset) as Array<keyof TextModel>).every((field) => {
        const expected = preset[field];
        return expected === undefined || sameNumber(model[field], expected);
    });
}

export function activePreset(model: TextModel): PresetId {
    for (const id of ["balanced", "conservative"] as const) {
        if (matchesModel(model, MODEL_PRESETS[id])) return id;
    }
    return "custom";
}

export function applyModelPreset(id: NamedPresetId, model: TextModel): TextModel {
    return { ...model, ...MODEL_PRESETS[id] };
}

export function factoryGates(): Record<IdGate, GateState> {
    return { ...FACTORY_GATES };
}
