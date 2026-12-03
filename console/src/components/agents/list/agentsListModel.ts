import type { Agente } from "../../../api/agents";
import type { Integracao } from "../../../api/integrations";
import type { Departamento } from "../../../api/structure";
import { getLocale, translate } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

export type AgentStatusFilter = "all" | "active" | "inactive" | "archived";

export type AgentChannelKey = "whatsapp" | "site" | "element";

export type AgentChannelFilter = "all" | AgentChannelKey;

export type AgentsFilter = {
    search: string;
    status: AgentStatusFilter;
    channel: AgentChannelFilter;
    activeOnly: boolean;
};

export type AgentRow = {
    agent: Agente;
    channelKey: AgentChannelKey | null;
    channelLabel: string | null;
    department: string;
    groups: number;
    snippets: number;
    knowledgePending: boolean;
    knowledgeUnknown: boolean;
};

const SITE_KINDS = ["site", "website", "web", "chat"];

const STATUS_LABEL: Record<string, TranslationKey> = {
    active: "assistantsScreen.statusActive",
    inactive: "assistantsScreen.statusInactive",
    archived: "assistantsScreen.statusArchived",
};

const STATUS_TONE: Record<string, "success" | "attention" | "muted"> = {
    active: "success",
    inactive: "attention",
    archived: "muted",
};

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

export function normalizeText(text: string): string {
    return text
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase();
}

export function channelKeyOf(integrations: Integracao[]): AgentChannelKey | null {
    const integration =
        integrations.find((item) => item.kind === "whatsapp") ?? integrations[0] ?? null;
    if (integration === null) return null;
    if (integration.kind === "whatsapp") return "whatsapp";
    if (SITE_KINDS.includes(integration.kind)) return "site";
    if (integration.kind === "element" || integration.kind === "matrix") return "element";
    return null;
}

export function channelLabelOf(integrations: Integracao[]): string | null {
    const key = channelKeyOf(integrations);
    if (key === "whatsapp") return translate("assistantsScreen.filterChannelWhatsapp");
    if (key === "site") return translate("assistantsScreen.filterChannelSite");
    if (key === "element") return translate("assistantsScreen.filterChannelElement");
    return null;
}

export function statusLabel(status: string): string {
    return translate(STATUS_LABEL[status] ?? "assistantsScreen.statusInactive");
}

export function statusTone(status: string): "success" | "attention" | "muted" {
    return STATUS_TONE[status] ?? "muted";
}

export function matchesFilter(row: AgentRow, filter: AgentsFilter): boolean {
    if (filter.activeOnly && row.agent.status !== "active") return false;
    if (filter.status !== "all" && row.agent.status !== filter.status) return false;
    if (filter.channel !== "all" && row.channelKey !== filter.channel) return false;
    const search = normalizeText(filter.search.trim());
    if (search === "") return true;
    return normalizeText(row.agent.name).includes(search);
}

export function departmentName(departments: Departamento[], id: string | null): string {
    if (id === null) return translate("assistantsScreen.emptyValue");
    const found = departments.find((item) => item.id === id);
    return found?.name ?? translate("assistantsScreen.emptyValue");
}

export function roleText(agent: Agente): string {
    const role = agent.description.trim();
    return role === "" ? translate("assistantsScreen.roleFallback") : role;
}

export function knowledgeText(row: AgentRow): string {
    if (row.groups === 0) return translate("assistantsScreen.knowledgeNone");
    const groups =
        row.groups === 1
            ? translate("assistantsScreen.groupCountOne")
            : translate("assistantsScreen.groupCountMany", { count: row.groups });
    const separator = translate("assistantsScreen.knowledgeSeparator");
    if (row.knowledgePending) {
        return `${groups}${separator}${translate("assistantsScreen.knowledgePending")}`;
    }
    if (row.knowledgeUnknown) {
        return `${groups}${separator}${translate("assistantsScreen.emptyValue")}`;
    }
    const snippets =
        row.snippets === 1
            ? translate("assistantsScreen.snippetCountOne")
            : translate("assistantsScreen.snippetCountMany", { count: row.snippets });
    return `${groups}${separator}${snippets}`;
}

export function relativeTime(at: number, now: number = Date.now()): string {
    const elapsed = Math.max(0, now - at);
    const format = new Intl.RelativeTimeFormat(getLocale(), { numeric: "auto" });
    if (elapsed < MINUTE_MS) return translate("assistantsScreen.timeNow");
    if (elapsed < HOUR_MS) return format.format(-Math.round(elapsed / MINUTE_MS), "minute");
    if (elapsed < DAY_MS) return format.format(-Math.round(elapsed / HOUR_MS), "hour");
    return format.format(-Math.round(elapsed / DAY_MS), "day");
}
