import { describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import {
    chosenRetention,
    companyConfig,
    companyDescription,
    modelUses,
    retentionChoice,
    statusLabelKey,
    statusTone,
} from "./companyData";

function agent(partial: Partial<Agent> & { id: string; name: string }): Agent {
    return {
        org_id: "org_1",
        slug: partial.name.toLowerCase().replace(/\s+/g, "-"),
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 0,
        updated_at: 0,
        ...partial,
    } as Agent;
}

describe("company retention", () => {
    it("maps stored days to the friendly choice", () => {
        expect(retentionChoice(undefined)).toEqual({ choice: "default", custom: "" });
        expect(retentionChoice(0)).toEqual({ choice: "forever", custom: "" });
        expect(retentionChoice(30)).toEqual({ choice: "30", custom: "" });
        expect(retentionChoice(60)).toEqual({ choice: "60", custom: "" });
        expect(retentionChoice(90)).toEqual({ choice: "90", custom: "" });
        expect(retentionChoice(45)).toEqual({ choice: "custom", custom: "45" });
    });

    it("turns the choice back into days", () => {
        expect(chosenRetention("default", "")).toBeNull();
        expect(chosenRetention("forever", "")).toBe(0);
        expect(chosenRetention("30", "")).toBe(30);
        expect(chosenRetention("custom", "45")).toBe(45);
        expect(chosenRetention("custom", "")).toBeUndefined();
        expect(chosenRetention("custom", "4.5")).toBeUndefined();
    });

    it("keeps other config keys and manages the description", () => {
        const config = { retention_days: 30, keep: true };
        expect(companyDescription(config)).toBe("");
        expect(companyConfig(config, "  Clinic  ", 60)).toEqual({
            retention_days: 60,
            keep: true,
            description: "Clinic",
        });
        expect(companyConfig({ description: "Old" }, "  ", null)).toEqual({});
        expect(companyDescription({ description: "Clinic" })).toBe("Clinic");
    });
});

describe("company status and models", () => {
    it("maps status to a label and tone", () => {
        expect(statusLabelKey("active")).toBe("company.aiStatusActive");
        expect(statusLabelKey("inactive")).toBe("company.aiStatusInactive");
        expect(statusLabelKey("archived")).toBe("company.aiStatusArchived");
        expect(statusTone("active")).toBe("success");
        expect(statusTone("inactive")).toBe("muted");
    });

    it("groups assistants by provider and model", () => {
        const uses = modelUses([
            agent({ id: "a", name: "Bia", provider: "openai", model: "gpt-4.1" }),
            agent({ id: "b", name: "Leo", provider: "openai", model: "gpt-4.1" }),
            agent({ id: "c", name: "Sofia", provider: "anthropic", model: "claude" }),
        ]);
        expect(uses).toHaveLength(2);
        expect(uses[0]?.provider).toBe("anthropic");
        expect(uses[0]?.agents).toHaveLength(1);
        expect(uses[1]?.model).toBe("gpt-4.1");
        expect(uses[1]?.agents).toHaveLength(2);
    });

    it("groups agents that inherit the instance model under an empty pair", () => {
        const uses = modelUses([
            agent({ id: "a", name: "Bia", provider: "", model: "" }),
            agent({ id: "b", name: "Leo", provider: "  ", model: " " }),
        ]);
        expect(uses).toHaveLength(1);
        expect(uses[0]?.provider).toBe("");
        expect(uses[0]?.model).toBe("");
        expect(uses[0]?.agents).toHaveLength(2);
    });
});
