import type { Agent } from "../../api/agents";
import type { Org } from "../../api/client";
import { retentionDays, withRetention } from "../../api/orgs";
import { translate } from "../../i18n";

export type CompanyTab = "data" | "ai" | "access" | "mcp" | "backup";

export type RetentionChoice =
    | "default"
    | "30"
    | "60"
    | "90"
    | "forever"
    | "custom";

export function companyDescription(config: Record<string, unknown> | undefined): string {
    const value = (config as Record<string, unknown> | undefined)?.["description"];
    return typeof value === "string" ? value : "";
}

export function retentionChoice(days: number | undefined): {
    choice: RetentionChoice;
    custom: string;
} {
    if (days === undefined) return { choice: "default", custom: "" };
    if (days === 0) return { choice: "forever", custom: "" };
    if (days === 30) return { choice: "30", custom: "" };
    if (days === 60) return { choice: "60", custom: "" };
    if (days === 90) return { choice: "90", custom: "" };
    return { choice: "custom", custom: String(days) };
}

export function chosenRetention(
    choice: RetentionChoice,
    custom: string,
): number | null | undefined {
    switch (choice) {
        case "default":
            return null;
        case "forever":
            return 0;
        case "30":
            return 30;
        case "60":
            return 60;
        case "90":
            return 90;
        case "custom": {
            const clean = custom.trim();
            if (clean === "" || !/^\d+$/.test(clean)) return undefined;
            return Number(clean);
        }
    }
}

export function companyConfig(
    config: Record<string, unknown> | undefined,
    description: string,
    days: number | null,
): Record<string, unknown> {
    const base = withRetention(config, days);
    const clean = description.trim();
    if (clean === "") {
        delete base["description"];
    } else {
        base["description"] = clean;
    }
    return base;
}

export function statusLabelKey(
    status: string,
): "company.aiStatusActive" | "company.aiStatusInactive" | "company.aiStatusArchived" {
    if (status === "inactive") return "company.aiStatusInactive";
    if (status === "archived") return "company.aiStatusArchived";
    return "company.aiStatusActive";
}

export function statusTone(status: string): "success" | "muted" {
    return status === "active" ? "success" : "muted";
}

export type ModelUse = {
    provider: string;
    model: string;
    agents: Agent[];
};

export function modelUses(agents: Agent[]): ModelUse[] {
    const groups = new Map<string, ModelUse>();
    for (const agent of agents) {
        const provider = (agent.provider ?? "").trim();
        const model = (agent.model ?? "").trim();
        const key = `${provider}|${model}`;
        const current = groups.get(key);
        if (current === undefined) {
            groups.set(key, { provider, model, agents: [agent] });
        } else {
            current.agents.push(agent);
        }
    }
    return [...groups.values()].sort((left, right) => {
        const byProvider = left.provider.localeCompare(right.provider);
        if (byProvider !== 0) return byProvider;
        return left.model.localeCompare(right.model);
    });
}

export function providerLabel(provider: string): string {
    const clean = provider.trim();
    if (clean === "") return "";
    const known: Record<string, string> = {
        openai: translate("company.providerOpenAiCompatible"),
        anthropic: "Anthropic",
        google: "Google",
        gemini: "Google Gemini",
        ollama: "Ollama",
        groq: "Groq",
    };
    return known[clean.toLocaleLowerCase()] ?? clean;
}

export function retentionValue(org: Org): string {
    const days = retentionDays(org);
    return days === undefined ? "" : String(days);
}
