import { randomUUID } from "node:crypto";
import { expect, test, type E2eHarness, type SinkClient } from "../fixtures";
import { t } from "../fixtures/i18n";
import type { ApiClient } from "../harness/api";
import {
    createAgent,
    createDepartment,
    createIntegration,
    createOrg,
    type JsonRecord,
} from "../harness/seed";
import { ChannelsPage } from "../pages/channels";
import { WhatsappPage } from "../pages/onboarding";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface FreshOrg {
    id: string;
    name: string;
}

async function freshOrg(api: ApiClient, harness: E2eHarness): Promise<FreshOrg> {
    const suffix = uniquePart();
    const created = await createOrg(api, harness.globalToken, {
        name: `E2E channels org ${suffix}`,
        slug: `e2e-chn-${suffix}`,
        externalTenantId: `e2e-chn-${suffix}`,
    });
    return { id: created.id, name: created.name ?? `E2E channels org ${suffix}` };
}

async function seedAgent(
    api: ApiClient,
    harness: E2eHarness,
    orgId: string,
): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(api, harness.globalToken, orgId, {
        name: `Channel Dept ${suffix}`,
    });
    return createAgent(api, harness.globalToken, orgId, {
        name: `Channel Agent ${suffix}`,
        slug: `e2e-chn-agent-${suffix}`,
        departmentId: department.id,
    });
}

interface IntegrationRecord {
    id: string;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    configuration?: Record<string, unknown> | null;
}

function effectiveInstance(integration: IntegrationRecord): string {
    const configured = integration.configuration?.["evolution_instance_name"];
    if (typeof configured === "string" && configured.trim() !== "") {
        return configured.trim();
    }
    return `poph-${integration.id.replace(/-/g, "").toLowerCase()}`;
}

async function listIntegrations(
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

async function whatsappState(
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

async function connectWhatsappViaApi(
    api: ApiClient,
    harness: E2eHarness,
    sink: SinkClient,
    orgId: string,
    agentId: string,
): Promise<{ integration: IntegrationRecord; instance: string }> {
    const instance = `e2e-chn-wa-${uniquePart()}`;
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
    await expect.poll(
        () => whatsappState(api, harness.globalToken, orgId, agentId, integration.id),
        { timeout: 60_000 },
    ).toBe("connected");
    return { integration: integration as unknown as IntegrationRecord, instance };
}

async function updateIntegrationViaApi(
    harness: E2eHarness,
    orgId: string,
    agentId: string,
    integration: IntegrationRecord,
    body: Record<string, unknown>,
): Promise<void> {
    const response = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${orgId}/agents/${agentId}/integrations/${integration.id}`,
        {
            method: "PATCH",
            headers: {
                authorization: `Bearer ${harness.globalToken}`,
                "content-type": "application/json",
                "if-match": String(integration.version),
            },
            body: JSON.stringify(body),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    expect(response.status, text).toBe(200);
}

test("[CHN-01] channels overview shows whatsapp, website and matrix cards", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    await createIntegration(api, harness.globalToken, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: `e2e-chn-card-${uniquePart()}` },
    });
    await tokenLogin(page, harness.globalToken);
    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.goto(org.id);
    await expect(channels.whatsappHeading()).toBeVisible({ timeout: 30_000 });
    await expect(channels.siteHeading()).toBeVisible({ timeout: 15_000 });
    await expect(channels.matrixHeading()).toBeVisible({ timeout: 15_000 });
    await channels.expectWhatsappDisconnected();
    await expect(channels.siteCard().getByText(t("channels.siteNotConfiguredTitle"))).toBeVisible({
        timeout: 15_000,
    });
    await expect(channels.matrixCard().getByText(t("channels.elementDisconnected"))).toBeVisible({
        timeout: 15_000,
    });
    await expect(channels.matrixConnectButton()).toBeVisible({ timeout: 15_000 });
});

test("[CHN-02] site chat drawer copies the snippet and toggles active state", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], {
        origin: harness.baseUrl,
    });
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    const agentSlug = String(agent.slug);
    const integration = await createIntegration(api, harness.globalToken, org.id, agent.id, {
        kind: "webchat",
    });
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
                return items.find((item) => item.id === integration.id)?.status ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("active");

    await tokenLogin(page, harness.globalToken);
    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.goto(org.id);
    await expect(channels.siteHeading()).toBeVisible({ timeout: 30_000 });
    await expect(channels.siteCard().getByText(t("channels.siteNotConfiguredTitle"))).toBeVisible({
        timeout: 15_000,
    });

    await channels.openSiteDrawerFromHeader();
    await expect
        .poll(
            async () => {
                const text = (await channels.siteSnippet().textContent()) ?? "";
                return text.includes(`data-assistant="${agentSlug}"`) && text.includes("/widget.js");
            },
            { timeout: 15_000 },
        )
        .toBe(true);
    await expect.poll(() => channels.switchChecked(channels.siteSwitch()), { timeout: 15_000 }).toBe(true);

    await channels.siteDrawerCopyButton().click();
    await expect(channels.siteDrawerCopiedButton()).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(
            async () => {
                const text = await page.evaluate(async () => {
                    try {
                        return await navigator.clipboard.readText();
                    } catch {
                        return "";
                    }
                });
                return text.includes(`data-assistant="${agentSlug}"`) && text.includes("/widget.js");
            },
            { timeout: 15_000 },
        )
        .toBe(true);

    await channels.siteSwitch().click();
    await channels.siteSaveButton().click();
    await expect(channels.siteDrawer().getByText(t("whatsapp.saved"))).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
                return items.find((item) => item.id === integration.id)?.status ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("inactive");

    await channels.closeSiteDrawer();
    await channels.openSiteDrawerFromHeader();
    await expect.poll(() => channels.switchChecked(channels.siteSwitch()), { timeout: 15_000 }).toBe(false);
    await channels.siteSwitch().click();
    await channels.siteSaveButton().click();
    await expect(channels.siteDrawer().getByText(t("whatsapp.saved"))).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
                return items.find((item) => item.id === integration.id)?.status ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("active");
    await channels.closeSiteDrawer();
});

test("[CHN-03] whatsapp connects through the sink and disconnects from channels @smoke @whatsapp-sink", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    await tokenLogin(page, harness.globalToken);
    const whatsapp = new WhatsappPage(page, harness.baseUrl);
    await whatsapp.gotoConnect(org.id, agent.id);
    await expect(whatsapp.nextDeviceButton()).toBeVisible({ timeout: 30_000 });
    await whatsapp.nextDeviceButton().click();
    await whatsapp.expectQrVisible(60_000);
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
                return items.some((item) => item.kind === "whatsapp");
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
    const integration = items.find((item) => item.kind === "whatsapp");
    expect(integration).toBeDefined();
    await sink.open(effectiveInstance(integration!));
    await whatsapp.checkConnectionButton().click();
    await whatsapp.expectConnected(60_000);
    await whatsapp.finishButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/channels");

    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.expectWhatsappConnected();
    await channels.openWhatsappDrawer();
    await expect(
        channels.whatsappDrawer().getByText(t("whatsapp.deviceConnected"), { exact: true }),
    ).toBeVisible({ timeout: 15_000 });
    await channels.disconnectWhatsapp();
    await expect(channels.notice(t("whatsapp.disconnectedNotice"))).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => channels.whatsappDrawer().count(), { timeout: 15_000 }).toBe(0);
    await channels.expectWhatsappDisconnected();
    await expect
        .poll(
            () => whatsappState(api, harness.globalToken, org.id, agent.id, integration!.id),
            { timeout: 30_000 },
        )
        .not.toBe("connected");
});

test("[CHN-03] whatsapp disconnect failure surfaces the error in the dialog", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    const { integration } = await connectWhatsappViaApi(api, harness, sink, org.id, agent.id);
    await tokenLogin(page, harness.globalToken);
    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.goto(org.id);
    await channels.expectWhatsappConnected();
    await channels.openWhatsappDrawer();

    await updateIntegrationViaApi(harness, org.id, agent.id, integration, { status: "inactive" });

    await channels.whatsappDrawerDisconnectButton().click();
    await expect(channels.disconnectDialog()).toBeVisible({ timeout: 15_000 });
    await channels.disconnectConfirmButton().click();
    await expect(channels.disconnectError()).toBeVisible({ timeout: 30_000 });
    await expect(channels.disconnectDialog()).toBeVisible({ timeout: 15_000 });

    const cancel = channels
        .disconnectDialog()
        .getByRole("button", { name: t("whatsapp.disconnectCancel"), exact: true });
    await cancel.click();
    await expect(channels.disconnectDialog()).toBeHidden({ timeout: 15_000 });
    await expect
        .poll(
            () => whatsappState(api, harness.globalToken, org.id, agent.id, integration.id),
            { timeout: 15_000 },
        )
        .toBe("connected");
});

test("[CHN-04] element matrix disabled shows the guided state", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    await createIntegration(api, harness.globalToken, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: `e2e-chn-el-${uniquePart()}` },
    });
    await tokenLogin(page, harness.globalToken);
    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.goto(org.id);
    await expect(channels.matrixHeading()).toBeVisible({ timeout: 30_000 });
    await expect(channels.matrixCard().getByText(t("channels.elementDisconnected"))).toBeVisible({
        timeout: 15_000,
    });
    await expect(channels.matrixCard().getByText(t("channels.elementBody")).first()).toBeVisible({
        timeout: 15_000,
    });

    await channels.openElementDrawer();
    await expect(
        channels.elementDrawer().getByText(t("element.drawerEnable")),
    ).toBeVisible({ timeout: 15_000 });
    await expect.poll(() => channels.switchChecked(channels.elementSwitch()), { timeout: 15_000 }).toBe(false);
    await expect(
        channels.elementDrawer().getByText(t("element.drawerSpacesTitle")),
    ).toBeVisible({ timeout: 15_000 });
    await channels.closeElementDrawer();

    await channels.gotoElement(org.id);
    await expect(channels.moduleOff()).toBeVisible({ timeout: 30_000 });
    await expect(channels.elementNotConfigured()).toBeVisible({ timeout: 15_000 });
    await expect(channels.enableModuleButton()).toBeVisible({ timeout: 15_000 });
});

test("[CHN-04] eco plugin schema drawer edits configuration in advanced channels", async ({
    page,
    api,
    harness,
    prefs,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness, org.id);
    const agentName = String(agent.name);
    const manifest = await api.request<{
        name: string;
        kind: string;
        configuration: {
            properties?: Record<string, { enum?: string[] }>;
            required?: string[];
        };
    }>("GET", `/admin/v1/orgs/${org.id}/manifests/eco`, harness.globalToken);
    expect(manifest.kind).toBe("eco");
    expect(manifest.name).not.toBe("");
    const properties = manifest.configuration.properties ?? {};
    const senderKey =
        manifest.configuration.required?.find((key) => properties[key] !== undefined) ??
        Object.keys(properties)[0] ??
        "";
    expect(senderKey).not.toBe("");
    const modeEntry = Object.entries(properties).find(
        ([key, schema]) => key !== senderKey && Array.isArray(schema.enum) && schema.enum.length > 0,
    );
    const sender = `Echo Sender ${uniquePart()}`;
    const integration = await createIntegration(api, harness.globalToken, org.id, agent.id, {
        kind: "eco",
        config: {
            [senderKey]: sender,
            ...(modeEntry !== undefined ? { [modeEntry[0]]: modeEntry[1].enum![0] } : {}),
        },
        secrets: { token: "e2e-eco-token" },
    });

    await prefs(page.context(), { mode: "advanced" });
    await tokenLogin(page, harness.globalToken);
    const channels = new ChannelsPage(page, harness.baseUrl);
    await channels.goto(org.id);
    await channels.expectManifestVisible(`${manifest.name} · v`);
    await channels.openSchemaFor(agentName);
    await expect
        .poll(() => channels.schemaConfigInput().inputValue(), { timeout: 15_000 })
        .toContain(sender);

    const renamedSender = `Echo Renamed ${uniquePart()}`;
    await channels.schemaConfigInput().fill(
        JSON.stringify(
            {
                [senderKey]: renamedSender,
                ...(modeEntry !== undefined ? { [modeEntry[0]]: modeEntry[1].enum![0] } : {}),
            },
            null,
            2,
        ),
    );
    await channels.schemaSaveButton().click();
    await expect(channels.schemaDrawer()).toBeHidden({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agent.id);
                const found = items.find((item) => item.id === integration.id);
                const value = found?.configuration?.[senderKey];
                return typeof value === "string" ? value : "";
            },
            { timeout: 30_000 },
        )
        .toBe(renamedSender);
});
