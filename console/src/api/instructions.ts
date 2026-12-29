
import { ApiError, request } from "./client";
import type { TranslationKey } from "../i18n/catalog";
import type { Locale } from "../i18n/types";

export type Principle = {
    rule: string;
    fallback_action: string;
};

export type FlowStep = {
    name: string;
    description: string;
    tools_used: string[];
    auto_from_template: boolean;
};

export type ToolConfig = {
    name: string;
    enabled: boolean;
    when_to_use: string;
};

export type Structured = {
    identity: {
        name: string;
        role: string;
        company: string;
        company_description: string;
    };
    principles: Principle[];
    scope: {
        does: string;
        does_not: string;
        handoff: { department_id: string; reasons: string[] };
    };
    flow_steps: FlowStep[];
    tone: {
        language: string;
        style: string;
        emoji_policy: string;
        format: string;
        extra_restrictions: string;
    };
    tools: ToolConfig[];
    extra_instructions: string;
};

export type Instructions = {
    agent_id: string;
    org_id: string;
    structured: Structured;
    markdown: string;
    derived_from_json: boolean;
    version: number;
    created_at: number;
    updated_at: number;
};

export const CONTINGENCY_ACTIONS: { "value": string; labelKey: TranslationKey }[] = [
    { "value": "say_dont_know", labelKey: "instructions.fallbackSayDontKnow" },
    { "value": "transfer", labelKey: "instructions.fallbackTransfer" },
    { "value": "escalate", labelKey: "instructions.fallbackEscalate" },
] as const;

export const IDIOMAS = [
    { "value": "pt-BR", labelKey: "instructions.languagePortuguese" },
    { "value": "en", labelKey: "instructions.languageEnglish" },
    { "value": "es", labelKey: "instructions.languageSpanish" },
] as const;

export const ESTILOS = [
    { "value": "professional", labelKey: "instructions.styleProfessional" },
    { "value": "casual", labelKey: "instructions.styleCasual" },
    { "value": "technical", labelKey: "instructions.styleTechnical" },
    { "value": "friendly", labelKey: "instructions.styleFriendly" },
] as const;

export const EMOJIS = [
    { "value": "moderate", labelKey: "instructions.emojiModerate" },
    { "value": "none", labelKey: "instructions.emojiNone" },
    { "value": "free", labelKey: "instructions.emojiFree" },
] as const;

export const FORMATS = [
    { "value": "simple_lists", labelKey: "instructions.formatSimpleLists" },
    { "value": "free_text", labelKey: "instructions.formatFreeText" },
    { "value": "tables", labelKey: "instructions.formatTables" },
] as const;

export const TOOLS: { name: string; labelKey: TranslationKey; descriptionKey: TranslationKey }[] = [
    {
        name: "consultar_base",
        labelKey: "instructions.toolConsultKnowledgeBase",
        descriptionKey: "instructions.toolConsultKnowledgeBaseDescription",
    },
    {
        name: "buscar_produto",
        labelKey: "instructions.toolSearchProduct",
        descriptionKey: "instructions.toolSearchProductDescription",
    },
    {
        name: "enviar_arquivo",
        labelKey: "instructions.toolSendFile",
        descriptionKey: "instructions.toolSendFileDescription",
    },
    {
        name: "transferir",
        labelKey: "instructions.toolTransfer",
        descriptionKey: "instructions.toolTransferDescription",
    },
    {
        name: "cart_add_item",
        labelKey: "instructions.toolCartAdd",
        descriptionKey: "instructions.toolCartAddDescription",
    },
    {
        name: "cart_remove_item",
        labelKey: "instructions.toolCartRemove",
        descriptionKey: "instructions.toolCartRemoveDescription",
    },
    {
        name: "cart_summary",
        labelKey: "instructions.toolCartSummary",
        descriptionKey: "instructions.toolCartSummaryDescription",
    },
    {
        name: "cart_clear",
        labelKey: "instructions.toolCartClear",
        descriptionKey: "instructions.toolCartClearDescription",
    },
    {
        name: "fluxo_iniciar",
        labelKey: "instructions.toolStartFlow",
        descriptionKey: "instructions.toolStartFlowDescription",
    },
    {
        name: "fluxo_executar_acao",
        labelKey: "instructions.toolRunFlowAction",
        descriptionKey: "instructions.toolRunFlowActionDescription",
    },
    {
        name: "fluxo_abandonar",
        labelKey: "instructions.toolAbandonFlow",
        descriptionKey: "instructions.toolAbandonFlowDescription",
    },
];

export const TOOL_NAMES = TOOLS.map((tool) => tool.name);

export function languageForLocale(locale: Locale): "pt-BR" | "en" {
    return locale === "pt-BR" ? "pt-BR" : "en";
}

function text(value: unknown, fallback = ""): string {
    return typeof value === "string" ? value : fallback;
}

function textArray(value: unknown): string[] {
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
}

function asRecord(value: unknown): Record<string, unknown> {
    return value !== null && typeof value === "object" && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : {};
}

export function defaultStructured(): Structured {
    return {
        identity: { name: "", role: "", company: "", company_description: "" },
        principles: [],
        scope: {
            does: "",
            does_not: "",
            handoff: { department_id: "", reasons: [] },
        },
        flow_steps: [],
        tone: {
            language: "pt-BR",
            style: "professional",
            emoji_policy: "moderate",
            format: "simple_lists",
            extra_restrictions: "",
        },
        tools: TOOLS.map((tool) => ({
            name: tool.name,
            enabled: tool.name === "consultar_base" || tool.name === "buscar_produto",
            when_to_use: "",
        })),
        extra_instructions: "",
    };
}

export function normalizeStructured(value: unknown): Structured {
    const root = asRecord(value);
    const identity = asRecord(root.identity);
    const scope = asRecord(root.scope);
    const handoff = asRecord(scope.handoff);
    const tone = asRecord(root.tone);
    const fallback = defaultStructured();

    const tools = Array.isArray(root.tools)
        ? root.tools.map((entry) => {
              const tool = asRecord(entry);
              return {
                  name: text(tool.name),
                  enabled: tool.enabled !== false,
                  when_to_use: text(tool.when_to_use),
              };
          })
        : fallback.tools;

    return {
        identity: {
            name: text(identity.name),
            role: text(identity.role),
            company: text(identity.company),
            company_description: text(identity.company_description),
        },
        principles: Array.isArray(root.principles)
            ? root.principles.map((entry) => {
                  const principle = asRecord(entry);
                  return {
                      rule: text(principle.rule),
                      fallback_action: text(principle.fallback_action, "say_dont_know"),
                  };
              })
            : [],
        scope: {
            does: text(scope.does),
            does_not: text(scope.does_not),
            handoff: {
                department_id: text(handoff.department_id),
                reasons: textArray(handoff.reasons),
            },
        },
        flow_steps: Array.isArray(root.flow_steps)
            ? root.flow_steps.map((entry) => {
                  const step = asRecord(entry);
                  return {
                      name: text(step.name),
                      description: text(step.description),
                      tools_used: textArray(step.tools_used),
                      auto_from_template: step.auto_from_template === true,
                  };
              })
            : [],
        tone: {
            language: text(tone.language, fallback.tone.language),
            style: text(tone.style, fallback.tone.style),
            emoji_policy: text(tone.emoji_policy, fallback.tone.emoji_policy),
            format: text(tone.format, fallback.tone.format),
            extra_restrictions: text(tone.extra_restrictions),
        },
        tools: tools,
        extra_instructions: text(root.extra_instructions),
    };
}

export function sameInstructions(a: Structured, b: Structured): boolean {
    return JSON.stringify(normalizeStructured(a)) === JSON.stringify(normalizeStructured(b));
}

function basePath(org: string, agent: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/instructions`;
}

export async function readInstructions(org: string, agent: string): Promise<Instructions | null> {
    try {
        const response = await request<Instructions>(`${basePath(org, agent)}/current`);
        return { ...response, structured: normalizeStructured(response.structured) };
    } catch (failure) {
        if (failure instanceof ApiError && failure.status === 404) return null;
        throw failure;
    }
}

export async function saveInstructions(
    org: string,
    agent: string,
    structured: Structured,
    version: number | null,
): Promise<Instructions> {
    const body = JSON.stringify({ structured: structured });
    const response =
        version === null
            ? await request<Instructions>(basePath(org, agent), { method: "POST", body: body })
            : await request<Instructions>(`${basePath(org, agent)}/current`, {
                  method: "PATCH",
                  headers: { "if-match": String(version) },
                  body: body,
              });
    return { ...response, structured: normalizeStructured(response.structured) };
}

export async function saveInstructionsMarkdown(
    org: string,
    agent: string,
    markdown: string,
    version: number | null,
): Promise<Instructions> {
    const body = JSON.stringify({ markdown: markdown });
    const response =
        version === null
            ? await request<Instructions>(basePath(org, agent), { method: "POST", body: body })
            : await request<Instructions>(`${basePath(org, agent)}/current`, {
                  method: "PATCH",
                  headers: { "if-match": String(version) },
                  body: body,
              });
    return { ...response, structured: normalizeStructured(response.structured) };
}
