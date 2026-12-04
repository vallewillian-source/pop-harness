
import { translate } from "../i18n";
import { ApiError, request, type Health } from "./client";
import { getManifest, type PluginManifest } from "./integrations";

export const METRIC_NAMES = {
    "queueTurns": "poph_turn_queue",
    "queueOutput": "poph_output_queue",
    "activeConversations": "poph_conversations_active",
    "agentsLoaded": "poph_agents_loaded",
    "processMemory": "poph_process_memory_bytes",
    "mainDatabase": "poph_harness_db_bytes",
    "databaseSearch": "poph_rag_db_bytes",
    "callsLlm": "poph_calls_llm_total",
    "errorsLlm": "poph_errors_llm_total",
    "callsJev": "poph_calls_jev_total",
    "errorsJev": "poph_errors_jev_total",
    "callsEvolution": "poph_calls_evolution_total",
    "errorsEvolution": "poph_errors_evolution_total",
    tokens: "poph_tokens_total",
} as const;

export type Measurements = Partial<Record<keyof typeof METRIC_NAMES, number>>;

export type InstanceHealth = {
    situation: "ok" | "degraded";
    "health": Health;
};

async function searchText(path: string, accepts: string): Promise<{ status: number; text: string }> {
    let response: Response;
    try {
        response = await fetch(path, { headers: { accept: accepts } });
    } catch {
        throw new ApiError(0, "network", translate("operation.apiOffline"));
    }
    return { status: response.status, text: await response.text() };
}

function readJson(text: string): unknown {
    if (!text) return undefined;
    try {
        return JSON.parse(text) as unknown;
    } catch {
        return undefined;
    }
}

export async function fetchHealth(): Promise<InstanceHealth> {
    const { status, text } = await searchText("/healthz", "application/json");
    const body = readJson(text) as Partial<Health> | undefined;
    if (status === 200 || status === 503) {
        if (body && typeof body.version === "string") {
            return {
                situation: status === 200 ? "ok" : "degraded",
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

export function parseMetrics(text: string): Measurements {
    const byName = new Map<string, number>();
    for (const line of text.split("\n")) {
        const cleared = line.trim();
        if (!cleared || cleared.startsWith("#")) continue;
        const parts = cleared.split(/\s+/);
        if (parts.length !== 2) continue;
        const name = parts[0] ?? "";
        const valueText = parts[1] ?? "";
        if (name.includes("{")) continue;
        const value = Number(valueText);
        if (!Number.isFinite(value)) continue;
        byName.set(name, value);
    }
    const measurements: Measurements = {};
    for (const [key, name] of Object.entries(METRIC_NAMES) as [keyof Measurements, string][]) {
        const value = byName.get(name);
        if (value !== undefined) measurements[key] = value;
    }
    return measurements;
}

export async function fetchMetrics(): Promise<Measurements> {
    const { status, text } = await searchText("/metrics", "text/plain");
    if (status !== 200) {
        throw new ApiError(status, "metrics", translate("operation.apiMetricsFailed", { status }));
    }
    return parseMetrics(text);
}

export type PluginItem = {
    kind: string;
    situation: "ok" | "unavailable";
    name?: string;
    version?: string;
    message?: string;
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
        if (registration.situation === "ok") {
            items.push({
                kind: registration.kind,
                situation: "ok",
                name: typeof registration.name === "string" ? registration.name : undefined,
                version: typeof registration.version === "string" ? registration.version : undefined,
            });
        } else {
            items.push({
                kind: registration.kind,
                situation: "unavailable",
                message:
                    typeof registration.message === "string" && registration.message
                        ? registration.message
                        : defaultUnavailableMessage(),
            });
        }
    }
    return items;
}

export async function fetchPlugin(org: string, kind: string): Promise<PluginManifest> {
    return getManifest(org, kind);
}

export function manifestSummary(manifest: PluginManifest): {
    configuration: number;
    secrets: number;
} {
    return {
        configuration: Object.keys(manifest.configuration?.properties ?? {}).length,
        secrets: Object.keys(manifest.secrets?.properties ?? {}).length,
    };
}


export type ClusterMapSummary = {
    "mode": "cluster" | "single_instance";
    "localInstance": string;
    "instanceDefault": string | null;
    "secretConfigured": boolean;
    "instances": { id: string; local: boolean }[];
    "quantityOrgs": number;
};

export type OrgSwitch = {
    org: string;
    from: string | null;
    to: string | null;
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
    const instances = Array.isArray(registration["instances"]) ? registration["instances"] : [];
    const orgs = asObject(registration.orgs);
    return {
        "mode": registration["mode"] === "cluster" ? "cluster" : "single_instance",
        "localInstance": typeof registration.instance_id === "string" ? registration.instance_id : "",
        "instanceDefault": textOrNull(registration.default_instance),
        "secretConfigured": registration["secret_configured"] === true,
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
    if (!registration || typeof registration["changed"] !== "boolean" || !asObject(registration["before"]) || !asObject(registration["after"])) {
        throw new ApiError(200, "format", translate("operation.apiClusterWithoutSummary"));
    }
    const trocas = Array.isArray(registration["orgs_that_swapped"]) ? registration["orgs_that_swapped"] : [];
    return {
        "changed": registration["changed"],
        "printBefore": typeof registration["fingerprint_before"] === "string" ? registration["fingerprint_before"] : "",
        "printAfter": typeof registration["fingerprint_after"] === "string" ? registration["fingerprint_after"] : "",
        "before": readSummary(registration["before"]),
        "after": readSummary(registration["after"]),
        "orgsChanged": trocas
            .map((item) => asObject(item))
            .filter((item): item is Record<string, unknown> => item !== null)
            .map((item) => ({
                org: typeof item.org === "string" ? item.org : "",
                from: textOrNull(item.from),
                to: textOrNull(item.to),
            })),
        "instancesAdded": textList(registration["instances_added"]),
        "instancesRemoved": textList(registration["instances_removed"]),
    };
}

export async function reloadCluster(): Promise<ReloadReport> {
    const body = await request<unknown>("/admin/v1/cluster/reload", { method: "POST" });
    return parseReport(body);
}
