import { expect } from "@playwright/test";
import { createIntegration } from "../harness/seed";
import type { ApiClient } from "../harness/api";
import type { E2eHarness, SinkClient } from "./index";
import { uniquePart } from "./index";

export interface IntegrationRecord {
    id: string;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    configuration?: Record<string, unknown> | null;
}

export function effectiveInstance(integration: IntegrationRecord): string {
    const configured = integration.configuration?.["evolution_instance_name"];
    if (typeof configured === "string" && configured.trim() !== "") {
        return configured.trim();
    }
    return `poph-${integration.id.replace(/-/g, "").toLowerCase()}`;
}

export async function listIntegrations(
    api: ApiClient,
    token: string,
    orgId: string,
    agentId: string,
): Promise<IntegrationRecord[]> {
    const body = await api.request<{ items: IntegrationRecord[] }>(
        "GET",
        `/admin/v1/orgs/${orgId}/agents/${agentId}/integrations?limit=200`,
        token,
    );
    return body.items;
}

export async function whatsappState(
    api: ApiClient,
    token: string,
    orgId: string,
    agentId: string,
    integrationId: string,
): Promise<string> {
    const state = await api.request<{ connection_state: string }>(
        "GET",
        `/admin/v1/orgs/${orgId}/agents/${agentId}/integrations/${integrationId}/whatsapp/state`,
        token,
    );
    return state.connection_state;
}

export async function connectWhatsappViaApi(
    api: ApiClient,
    harness: E2eHarness,
    sink: SinkClient,
    orgId: string,
    agentId: string,
    prefix: string,
): Promise<{ integration: IntegrationRecord; instance: string }> {
    const instance = `${prefix}-${uniquePart()}`;
    const integration = await createIntegration(api, harness.globalToken, orgId, agentId, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const version = typeof integration.version === "number" ? integration.version : 1;
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${orgId}/agents/${agentId}/integrations/${integration.id}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${harness.globalToken}`,
                "content-type": "application/json",
                "if-match": String(version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    await expect
        .poll(
            () => whatsappState(api, harness.globalToken, orgId, agentId, integration.id),
            { timeout: 60_000 },
        )
        .toBe("connected");
    return { integration: integration as unknown as IntegrationRecord, instance };
}
