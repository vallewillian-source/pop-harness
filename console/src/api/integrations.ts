
import { ApiError, request } from "./client";
import type { SchemaObject } from "../components/FormSchema";
import { translate } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";

export type Integration = {
    id: string;
    agent_id: string | null;
    owner_kind?: "agent" | "member" | "none";
    owner_actor_id?: string | null;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    "has_secret": boolean;
    configuration?: Record<string, unknown> | null;
    "secrets_filled"?: string[] | null;
};

export const INTEGRATION_STATUSES = [
    {
        "value": "active",
        get "label"() {
            return translate("integrations.statusActive");
        },
    },
    {
        "value": "inactive",
        get "label"() {
            return translate("integrations.statusInactive");
        },
    },
    {
        "value": "archived",
        get "label"() {
            return translate("integrations.statusArchived");
        },
    },
] as const;

export type IntegrationStatus = (typeof INTEGRATION_STATUSES)[number]["value"];

const CONNECTION_LABEL_KEYS: Record<string, TranslationKey> = {
    connected: "integrations.connectionConnected",
    disconnected: "integrations.connectionDisconnected",
    awaiting_scan: "integrations.connectionAwaitingScan",
    connecting: "integrations.connectionConnecting",
};

export function connectionLabel(state: string): string {
    const key = CONNECTION_LABEL_KEYS[state];
    return key ? translate(key) : state;
}

export const KIND_WHATSAPP = "whatsapp";

export const LIMIT_INTEGRATION_LIST = 200;

export const LIMIT_KIND = 60;

function base(org: string, agent: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/integrations`;
}

export async function listIntegrations(org: string, agent: string): Promise<Integration[]> {
    const response = await request<{ items: Integration[]; next_cursor?: string | null }>(
        `${base(org, agent)}?limit=${LIMIT_INTEGRATION_LIST}`,
    );
    return response.items;
}

export async function getIntegration(
    org: string,
    agent: string,
    id: string,
): Promise<Integration> {
    return request<Integration>(`${base(org, agent)}/${encodeURIComponent(id)}`);
}

export async function createIntegration(
    org: string,
    agent: string,
    kind: string,
    data: IntegrationData = {},
): Promise<Integration> {
    return request<Integration>(base(org, agent), {
        method: "POST",
        body: JSON.stringify(integrationBody(kind, data)),
    });
}

export type IntegrationData = {
    status?: IntegrationStatus;
    configuration?: Record<string, unknown>;
    secrets?: Record<string, string>;
};

function integrationBody(
    kind: string | null,
    data: IntegrationData,
): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    if (kind !== null) body["kind"] = kind;
    if (data.status !== undefined) body["status"] = data.status;
    if (data.configuration !== undefined) body["config_json"] = data.configuration;
    if (data.secrets !== undefined && Object.keys(data.secrets).length > 0) {
        body["secrets"] = data.secrets;
    }
    return body;
}

export async function updateIntegration(
    org: string,
    agent: string,
    id: string,
    version: number,
    data: IntegrationData,
): Promise<Integration> {
    return request<Integration>(`${base(org, agent)}/${encodeURIComponent(id)}`, {
        method: "PATCH",
        headers: { "if-match": String(version) },
        body: JSON.stringify(integrationBody(null, data)),
    });
}

export async function deleteIntegration(
    org: string,
    agent: string,
    id: string,
): Promise<void> {
    await request<{ deleted: boolean }>(`${base(org, agent)}/${encodeURIComponent(id)}`, {
        method: "DELETE",
    });
}

export type OrgIntegrationCreate = {
    kind: string;
    status?: IntegrationStatus;
    agent_id?: string | null;
    owner_actor_id?: string | null;
    configuration?: Record<string, unknown>;
    secrets?: Record<string, string>;
};

export type OrgIntegrationUpdate = {
    status?: IntegrationStatus;
    agent_id?: string | null;
    owner_actor_id?: string | null;
    configuration?: Record<string, unknown>;
    secrets?: Record<string, string>;
};

function orgBase(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/integrations`;
}

function orgIntegrationBody(data: {
    status?: IntegrationStatus;
    agent_id?: string | null;
    owner_actor_id?: string | null;
    configuration?: Record<string, unknown>;
    secrets?: Record<string, string>;
}): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    if (data.agent_id !== undefined) body["agent_id"] = data.agent_id;
    if (data.owner_actor_id !== undefined) body["owner_actor_id"] = data.owner_actor_id;
    if (data.status !== undefined) body["status"] = data.status;
    if (data.configuration !== undefined) body["config_json"] = data.configuration;
    if (data.secrets !== undefined && Object.keys(data.secrets).length > 0) {
        body["secrets"] = data.secrets;
    }
    return body;
}

export async function listOrgIntegrations(
    org: string,
    options: { owner?: string } = {},
): Promise<Integration[]> {
    const query = new URLSearchParams({ limit: String(LIMIT_INTEGRATION_LIST) });
    if (options.owner !== undefined) query.set("owner_actor_id", options.owner);
    const response = await request<{ items: Integration[]; next_cursor?: string | null }>(
        `${orgBase(org)}?${query.toString()}`,
    );
    return response.items;
}

export async function createOrgIntegration(
    org: string,
    data: OrgIntegrationCreate,
): Promise<Integration> {
    return request<Integration>(orgBase(org), {
        method: "POST",
        body: JSON.stringify({ kind: data.kind, ...orgIntegrationBody(data) }),
    });
}

export async function getOrgIntegration(org: string, id: string): Promise<Integration> {
    return request<Integration>(`${orgBase(org)}/${encodeURIComponent(id)}`);
}

export async function updateOrgIntegration(
    org: string,
    id: string,
    version: number,
    data: OrgIntegrationUpdate,
): Promise<Integration> {
    return request<Integration>(`${orgBase(org)}/${encodeURIComponent(id)}`, {
        method: "PATCH",
        headers: { "if-match": String(version) },
        body: JSON.stringify(orgIntegrationBody(data)),
    });
}

export async function deleteOrgIntegration(org: string, id: string): Promise<void> {
    await request<{ deleted: boolean }>(`${orgBase(org)}/${encodeURIComponent(id)}`, {
        method: "DELETE",
    });
}


export type PluginManifest = {
    name: string;
    kind: string;
    version: string;
    configuration: SchemaObject;
    secrets?: SchemaObject | null;
};

export async function getManifest(org: string, kind: string): Promise<PluginManifest> {
    return request<PluginManifest>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/manifests/${encodeURIComponent(kind)}`,
    );
}

export function noManifestForType(failure: unknown): boolean {
    return failure instanceof ApiError && failure.status === 404;
}


export type WhatsappQr = {
    qrcode: {
        base64?: string | null;
        code?: string | null;
        count?: number | null;
    } | null;
    pairing_code?: string | null;
    state: string;
    connection_state: string;
    instance?: string;
    "expires_at"?: string | null;
    phone?: string | null;
    inbound?: "ready" | "not_configured" | string;
};

export type WhatsappState = {
    state: string;
    connection_state: string;
    instance?: string;
    phone?: string | null;
    inbound?: "ready" | "not_configured" | string;
};

export type WhatsappDisconnect = {
    connection_state: string;
    disconnected: boolean;
    instance?: string;
};

function whatsappBase(org: string, agent: string, id: string): string {
    return `${base(org, agent)}/${encodeURIComponent(id)}/whatsapp`;
}

export async function generateWhatsappQr(
    org: string,
    agent: string,
    id: string,
    version: number,
    number?: string,
): Promise<WhatsappQr> {
    const body = number ? JSON.stringify({ number: number }) : undefined;
    return request<WhatsappQr>(`${whatsappBase(org, agent, id)}/qrcode`, {
        method: "POST",
        headers: { "if-match": String(version) },
        body: body,
    });
}

export async function readWhatsappState(
    org: string,
    agent: string,
    id: string,
): Promise<WhatsappState> {
    return request<WhatsappState>(`${whatsappBase(org, agent, id)}/state`);
}

export async function disconnectWhatsapp(
    org: string,
    agent: string,
    id: string,
    version: number,
): Promise<WhatsappDisconnect> {
    return request<WhatsappDisconnect>(`${whatsappBase(org, agent, id)}/disconnect`, {
        method: "POST",
        headers: { "if-match": String(version) },
    });
}

function orgWhatsappBase(org: string, id: string): string {
    return `${orgBase(org)}/${encodeURIComponent(id)}/whatsapp`;
}

export async function generateOrgWhatsappQr(
    org: string,
    id: string,
    version: number,
    number?: string,
): Promise<WhatsappQr> {
    const body = number ? JSON.stringify({ number }) : undefined;
    return request<WhatsappQr>(`${orgWhatsappBase(org, id)}/qrcode`, {
        method: "POST",
        headers: { "if-match": String(version) },
        body,
    });
}

export async function readOrgWhatsappState(
    org: string,
    id: string,
): Promise<WhatsappState> {
    return request<WhatsappState>(`${orgWhatsappBase(org, id)}/state`);
}

export async function disconnectOrgWhatsapp(
    org: string,
    id: string,
    version: number,
): Promise<WhatsappDisconnect> {
    return request<WhatsappDisconnect>(`${orgWhatsappBase(org, id)}/disconnect`, {
        method: "POST",
        headers: { "if-match": String(version) },
    });
}

export function qrSource(base64: string): string {
    return base64.startsWith("data:") ? base64 : `data:image/png;base64,${base64}`;
}

export type WhatsappFailure = { text: string; "code"?: string; "hint"?: string };

const WHATSAPP_TIP_KEYS: Record<string, TranslationKey> = {
    "whatsapp_not_configured": "integrations.whatsappTipNotConfigured",
    "evolution_unavailable": "integrations.whatsappTipEvolutionUnavailable",
    "integration_not_whatsapp": "integrations.whatsappTipNotWhatsapp",
    "evolution_refused": "integrations.whatsappTipEvolutionRefused",
    "evolution_without_qr": "integrations.whatsappTipEvolutionNoQr",
    version_conflict: "integrations.whatsappTipVersionConflict",
    precondition_required: "integrations.whatsappTipPreconditionRequired",
};

export function explainWhatsappFailure(failure: unknown): WhatsappFailure {
    if (failure instanceof ApiError) {
        const tipKey = WHATSAPP_TIP_KEYS[failure["code"]];
        return {
            text: failure.message,
            "code": failure["code"],
            "hint": tipKey ? translate(tipKey) : undefined,
        };
    }
    if (failure instanceof Error) {
        return { text: failure.message };
    }
    return { text: translate("integrations.whatsappUnexpectedFailure") };
}

export function validateIntegration(fields: {
    kind: string;
    situation: string;
    "editing": boolean;
}): Record<string, string> {
    const errors: Record<string, string> = {};
    if (!fields["editing"]) {
        const kind = fields.kind.trim();
        if (kind === "") {
            errors["kind"] = translate("integrations.validationKindRequired");
        } else if (kind.length > LIMIT_KIND) {
            errors["kind"] = translate("integrations.validationKindMaxLength", { max: LIMIT_KIND });
        }
    }
    if (!INTEGRATION_STATUSES.some((situation) => situation["value"] === fields.situation)) {
        errors["situation"] = translate("integrations.validationStatusRequired");
    }
    return errors;
}
