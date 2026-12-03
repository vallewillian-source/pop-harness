
import { translate } from "../i18n";
import { ApiError, request, type Health } from "./client";
import { getManifest, type PluginManifest } from "./integrations";

export const METRIC_NAMES = {
    "queueTurns": "poph_fila_turnos",
    "queueOutput": "poph_fila_saida",
    "activeConversations": "poph_conversas_ativas",
    "agentsLoaded": "poph_agentes_carregados",
    "processMemory": "poph_memoria_processo_bytes",
    "mainDatabase": "poph_harness_db_bytes",
    "databaseSearch": "poph_rag_db_bytes",
    "callsLlm": "poph_chamadas_llm_total",
    "errorsLlm": "poph_erros_llm_total",
    "callsJev": "poph_chamadas_jev_total",
    "errorsJev": "poph_erros_jev_total",
    "callsEvolution": "poph_chamadas_evolution_total",
    "errorsEvolution": "poph_erros_evolution_total",
    tokens: "poph_tokens_total",
} as const;

export type Measurements = Partial<Record<keyof typeof METRIC_NAMES, number>>;

export type InstanceHealth = {
    situacao: "ok" | "degradada";
    "health": Health;
};

async function searchText(path: string, accepts: string): Promise<{ status: number; texto: string }> {
    let response: Response;
    try {
        response = await fetch(path, { headers: { accept: accepts } });
    } catch {
        throw new ApiError(0, "rede", translate("operation.apiOffline"));
    }
    return { status: response.status, texto: await response.text() };
}

function readJson(texto: string): unknown {
    if (!texto) return undefined;
    try {
        return JSON.parse(texto) as unknown;
    } catch {
        return undefined;
    }
}

export async function fetchHealth(): Promise<InstanceHealth> {
    const { status, texto } = await searchText("/healthz", "application/json");
    const body = readJson(texto) as Partial<Health> | undefined;
    if (status === 200 || status === 503) {
        if (body && typeof body.version === "string") {
            return {
                situacao: status === 200 ? "ok" : "degradada",
                "health": body as Health,
            };
        }
        throw new ApiError(
            status,
            "healthz",
            translate("operation.apiHealthWithoutSummary", { status }),
        );
    }
    throw new ApiError(status, "healthz", translate("operation.apiHealthFailed", { status }));
}

export function parseMetrics(texto: string): Measurements {
    const byName = new Map<string, number>();
    for (const line of texto.split("\n")) {
        const cleared = line.trim();
        if (!cleared || cleared.startsWith("#")) continue;
        const parts = cleared.split(/\s+/);
        if (parts.length !== 2) continue;
        const nome = parts[0] ?? "";
        const valueText = parts[1] ?? "";
        if (nome.includes("{")) continue;
        const value = Number(valueText);
        if (!Number.isFinite(value)) continue;
        byName.set(nome, value);
    }
    const measurements: Measurements = {};
    for (const [chave, nome] of Object.entries(METRIC_NAMES) as [keyof Measurements, string][]) {
        const value = byName.get(nome);
        if (value !== undefined) measurements[chave] = value;
    }
    return measurements;
}

export async function fetchMetrics(): Promise<Measurements> {
    const { status, texto } = await searchText("/metrics", "text/plain");
    if (status !== 200) {
        throw new ApiError(status, "metrics", translate("operation.apiMetricsFailed", { status }));
    }
    return parseMetrics(texto);
}

export type PluginItem = {
    kind: string;
    situacao: "ok" | "indisponivel";
    nome?: string;
    versao?: string;
    mensagem?: string;
};

function defaultUnavailableMessage(): string {
    return translate("operation.apiPluginUnavailable");
}

export async function listPlugins(org: string): Promise<PluginItem[]> {
    const body = await request<{ items?: unknown } | undefined>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/manifests`,
    );
    const rawItems: unknown[] = Array.isArray(body?.items) ? (body?.items as unknown[]) : [];
    const items: PluginItem[] = [];
    for (const raw of rawItems) {
        if (!raw || typeof raw !== "object") continue;
        const registration = raw as Record<string, unknown>;
        if (typeof registration.kind !== "string" || !registration.kind) continue;
        if (registration.situacao === "ok") {
            items.push({
                kind: registration.kind,
                situacao: "ok",
                nome: typeof registration.nome === "string" ? registration.nome : undefined,
                versao: typeof registration.versao === "string" ? registration.versao : undefined,
            });
        } else {
            items.push({
                kind: registration.kind,
                situacao: "indisponivel",
                mensagem:
                    typeof registration.mensagem === "string" && registration.mensagem
                        ? registration.mensagem
                        : defaultUnavailableMessage(),
            });
        }
    }
    return items;
}

export async function fetchPlugin(org: string, kind: string): Promise<PluginManifest> {
    return getManifest(org, kind);
}

export function manifestSummary(manifesto: PluginManifest): {
    configuracao: number;
    segredos: number;
} {
    return {
        configuracao: Object.keys(manifesto.configuracao?.properties ?? {}).length,
        segredos: Object.keys(manifesto.segredos?.properties ?? {}).length,
    };
}


export type ClusterMapSummary = {
    "mode": "cluster" | "instancia_unica";
    "localInstance": string;
    "instanceDefault": string | null;
    "secretConfigured": boolean;
    "instances": { id: string; local: boolean }[];
    "quantityOrgs": number;
};

export type OrgSwitch = {
    org: string;
    de: string | null;
    para: string | null;
};

export type ReloadReport = {
    "changed": boolean;
    "printBefore": string;
    "printAfter": string;
    "before": ClusterMapSummary;
    "after": ClusterMapSummary;
    "orgsChanged": OrgSwitch[];
    "instancesAdded": string[];
    "instancesRemoved": string[];
};

function asObject(value: unknown): Record<string, unknown> | null {
    return value !== null && typeof value === "object" && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function textOrNull(value: unknown): string | null {
    return typeof value === "string" && value !== "" ? value : null;
}

function textList(value: unknown): string[] {
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
}

function readSummary(raw: unknown): ClusterMapSummary {
    const registration = asObject(raw) ?? {};
    const instances = Array.isArray(registration["instancias"]) ? registration["instancias"] : [];
    const orgs = asObject(registration.orgs);
    return {
        "mode": registration["modo"] === "cluster" ? "cluster" : "instancia_unica",
        "localInstance": typeof registration.instance_id === "string" ? registration.instance_id : "",
        "instanceDefault": textOrNull(registration.default_instance),
        "secretConfigured": registration["segredo_configurado"] === true,
        "instances": instances
            .map((item) => asObject(item))
            .filter((item): item is Record<string, unknown> => item !== null)
            .map((item) => ({
                id: typeof item.id === "string" ? item.id : "",
                local: item.local === true,
            })),
        "quantityOrgs": orgs ? Object.keys(orgs).length : 0,
    };
}

export function parseReport(body: unknown): ReloadReport {
    const registration = asObject(body);
    if (!registration || typeof registration["mudou"] !== "boolean" || !asObject(registration["antes"]) || !asObject(registration["depois"])) {
        throw new ApiError(200, "formato", translate("operation.apiClusterWithoutSummary"));
    }
    const trocas = Array.isArray(registration["orgs_que_trocaram"]) ? registration["orgs_que_trocaram"] : [];
    return {
        "changed": registration["mudou"],
        "printBefore": typeof registration["fingerprint_antes"] === "string" ? registration["fingerprint_antes"] : "",
        "printAfter": typeof registration["fingerprint_depois"] === "string" ? registration["fingerprint_depois"] : "",
        "before": readSummary(registration["antes"]),
        "after": readSummary(registration["depois"]),
        "orgsChanged": trocas
            .map((item) => asObject(item))
            .filter((item): item is Record<string, unknown> => item !== null)
            .map((item) => ({
                org: typeof item.org === "string" ? item.org : "",
                de: textOrNull(item.de),
                para: textOrNull(item.para),
            })),
        "instancesAdded": textList(registration["instancias_adicionadas"]),
        "instancesRemoved": textList(registration["instancias_removidas"]),
    };
}

export async function reloadCluster(): Promise<ReloadReport> {
    const body = await request<unknown>("/admin/v1/cluster/reload", { method: "POST" });
    return parseReport(body);
}
