import type { TranslationKey } from "../../i18n/catalog";

export type AgentTabId =
    | "speech"
    | "knowledge"
    | "service"
    | "files"
    | "test"
    | "advanced";

export type AgentTab = {
    id: AgentTabId;
    segment: string;
    labelKey: TranslationKey;
    advancedOnly?: boolean;
};

export const AGENT_TABS: readonly AgentTab[] = [
    { id: "speech", segment: "instructions", labelKey: "agentTabs.comoFala" },
    { id: "knowledge", segment: "knowledge-base", labelKey: "agentTabs.conhecimento" },
    { id: "service", segment: "atendimento", labelKey: "agentTabs.atendimento" },
    { id: "files", segment: "files", labelKey: "agentTabs.arquivos" },
    { id: "test", segment: "test-chat", labelKey: "agentTabs.testar" },
    { id: "advanced", segment: "avancado", labelKey: "agentTabs.avancado", advancedOnly: true },
];

export function agentsPath(orgId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/agents`;
}

export function newAgentPath(orgId: string): string {
    return `${agentsPath(orgId)}/new`;
}

export function agentBasePath(orgId: string, agentId: string): string {
    return `${agentsPath(orgId)}/${encodeURIComponent(agentId)}`;
}

export function agentTabPath(orgId: string, agentId: string, tab: AgentTabId): string {
    const found = AGENT_TABS.find((item) => item.id === tab) ?? AGENT_TABS[0];
    return `${agentBasePath(orgId, agentId)}/${found?.segment ?? "instructions"}`;
}

export function agentTabFromPath(pathname: string): AgentTabId {
    const segment = pathname.split("/").filter(Boolean).at(-1) ?? "";
    if (segment === "routing" || segment === "integrations") return "service";
    if (segment === "model-jev") return "advanced";
    const found = AGENT_TABS.find((item) => item.segment === segment);
    return found?.id ?? "speech";
}
