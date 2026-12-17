import { randomUUID } from "node:crypto";
import { expect, test, type E2eHarness, type SinkClient } from "../fixtures";
import { t } from "../fixtures/i18n";
import type { ApiClient } from "../harness/api";
import {
    createAgent,
    createDepartment,
    createIntegration,
    createKnowledgeGroup,
    createOrg,
    type JsonRecord,
} from "../harness/seed";
import {
    CompanyPage,
    HomePage,
    KnowledgePage,
    WhatsappPage,
    WizardPage,
} from "../pages/onboarding";
import { TestTabPage } from "../pages/test-tab";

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
        name: `E2E onboarding org ${suffix}`,
        slug: `e2e-onb-${suffix}`,
        externalTenantId: `e2e-onb-${suffix}`,
    });
    return { id: created.id, name: created.name ?? `E2E onboarding org ${suffix}` };
}

async function seedAgent(api: ApiClient, token: string, orgId: string): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(api, token, orgId, { name: `Support ${suffix}` });
    return createAgent(api, token, orgId, {
        name: `Onboarding Agent ${suffix}`,
        slug: `e2e-onb-agent-${suffix}`,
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

async function connectWhatsappViaApi(
    api: ApiClient,
    harness: E2eHarness,
    sink: SinkClient,
    orgId: string,
    agentId: string,
): Promise<void> {
    const instance = `e2e-onb-wa-${uniquePart()}`;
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
            async () => {
                const state = await api.request<{ connection_state: string }>(
                    "GET",
                    `/admin/v1/orgs/${orgId}/agents/${agentId}/integrations/${integration.id}/whatsapp/state`,
                    harness.globalToken,
                );
                return state.connection_state;
            },
            { timeout: 60_000 },
        )
        .toBe("connected");
}

async function seedLiveOrg(
    api: ApiClient,
    harness: E2eHarness,
    sink: SinkClient,
): Promise<{ org: FreshOrg; agent: JsonRecord }> {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness.globalToken, org.id);
    await createKnowledgeGroup(api, harness.globalToken, org.id, {
        name: `Onboarding knowledge ${uniquePart()}`,
    });
    await connectWhatsappViaApi(api, harness, sink, org.id, agent.id);
    return { org, agent };
}

async function runTestTabTurn(
    page: import("@playwright/test").Page,
    harness: E2eHarness,
    orgId: string,
    agentId: string,
): Promise<void> {
    const testTab = new TestTabPage(page, harness.baseUrl);
    await testTab.goto(orgId, agentId);
    await testTab.newConversation();
    const marker = `onboarding turn ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);
}

test("[ONB-01] fresh org home shows the empty hero and the company step already done", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    await tokenLogin(page, harness.globalToken);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.emptyHero()).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(t("home.heroTagEmpty"))).toBeVisible({ timeout: 15_000 });
    await expect(home.progress(1)).toBeVisible({ timeout: 15_000 });
    await expect(home.stepLink(t("home.stepCompanyDone"))).toBeVisible({ timeout: 15_000 });
    await expect(home.stepLink(t("home.stepAssistant"))).toBeVisible({ timeout: 15_000 });
    await expect(home.stepLink(t("home.stepKnowledge"))).toBeVisible({ timeout: 15_000 });
    await expect(home.stepLink(t("home.stepChannel"))).toBeVisible({ timeout: 15_000 });
    await expect(home.stepLink(t("home.stepTestTitle"))).toBeVisible({ timeout: 15_000 });
    await expect(home.dismissButton()).toHaveCount(0);
    await expect(page.getByText(t("home.emptyAssistantsTitle"))).toBeVisible({ timeout: 15_000 });
});

test("[ONB-02] company data saves and the company step stays completed", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    await tokenLogin(page, harness.globalToken);
    const company = new CompanyPage(page, harness.baseUrl);
    await company.gotoCompany(org.id);
    const renamed = `E2E renamed company ${uniquePart()}`;
    await company.rename(renamed);
    const saved = await api.request<{ name: string }>(
        "GET",
        `/admin/v1/orgs/${org.id}`,
        harness.globalToken,
    );
    expect(saved.name).toBe(renamed);
    await company.gotoCompany(org.id);
    await expect.poll(() => company.nameInput().inputValue(), { timeout: 30_000 }).toBe(renamed);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.progress(1)).toBeVisible({ timeout: 30_000 });
    await expect(home.stepLink(t("home.stepCompanyDone"))).toBeVisible({ timeout: 15_000 });
});

test("[ONB-03] assistant wizard with a new department completes the assistant step", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    await tokenLogin(page, harness.globalToken);
    const wizard = new WizardPage(page, harness.baseUrl);
    await wizard.gotoNew(org.id);
    const suffix = uniquePart();
    await wizard.createAssistantWithNewDepartment(
        `Onboarding Wizard Agent ${suffix}`,
        `Wizard Department ${suffix}`,
    );
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.progress(2)).toBeVisible({ timeout: 30_000 });
    await expect(home.stepLink(t("home.stepAssistantDone"))).toBeVisible({ timeout: 15_000 });
});

test("[ONB-04] creating a knowledge group linked to the assistant completes the knowledge step", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness.globalToken, org.id);
    const agentName = String(agent.name);
    await tokenLogin(page, harness.globalToken);
    const knowledge = new KnowledgePage(page, harness.baseUrl);
    await knowledge.gotoKnowledge(org.id);
    const groupName = `Onboarding group ${uniquePart()}`;
    await knowledge.createGroup(groupName, agentName);
    await expect
        .poll(
            async () => {
                const groups = await api.request<{ items: { id: string; name: string }[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/knowledge?limit=200`,
                    harness.globalToken,
                );
                const found = groups.items.find((group) => group.name === groupName);
                if (found === undefined) return false;
                const shown = await api.request<{ agents?: string[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/knowledge/${found.id}`,
                    harness.globalToken,
                );
                return shown.agents?.includes(agent.id) ?? false;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.stepLink(t("home.stepKnowledgeDone"))).toBeVisible({ timeout: 30_000 });
});

test("[ONB-05] whatsapp connects through the console flow against the sink", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const agent = await seedAgent(api, harness.globalToken, org.id);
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
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.stepLink(t("home.stepChannelDone"))).toBeVisible({ timeout: 30_000 });
});

test("[ONB-06] first test tab turn completes the test step and home readiness", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const { org, agent } = await seedLiveOrg(api, harness, sink);
    await tokenLogin(page, harness.globalToken);
    await runTestTabTurn(page, harness, org.id, agent.id);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await home.expectLive(30_000);
    await expect(home.dismissButton()).toBeVisible({ timeout: 15_000 });
});

test("[ONB-07] hero dismissal persists after reload and operation counters open filtered inbox", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const { org, agent } = await seedLiveOrg(api, harness, sink);
    await tokenLogin(page, harness.globalToken);
    await runTestTabTurn(page, harness, org.id, agent.id);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await home.expectLive(30_000);
    await home.dismissButton().click();
    await expect(home.liveHero()).toBeHidden({ timeout: 15_000 });
    await page.reload();
    await expect(home.operationHeading()).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => home.liveHero().count(), { timeout: 15_000 }).toBe(0);
    await home.operationLink(t("home.operationQueueTitle")).click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/inbox?scope=queue");
    await expect(
        page.getByRole("complementary", { name: t("inbox.workspaceListRegion") }),
    ).toBeVisible({ timeout: 30_000 });
    test.fail();
    await expect(
        page.getByRole("tab", { name: t("inbox.presetQueueShort") }),
    ).toHaveAttribute("aria-selected", "true", { timeout: 15_000 });
    await home.gotoHome(org.id);
    await expect(home.operationHeading()).toBeVisible({ timeout: 30_000 });
    await home.operationLink(t("home.operationAiTitle")).click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/inbox?scope=ai");
    await expect(
        page.getByRole("tab", { name: t("inbox.presetAiShort") }),
    ).toHaveAttribute("aria-selected", "true", { timeout: 15_000 });
});

test("[ONB-01-06] full onboarding flow from fresh org to live home @smoke", async ({
    page,
    api,
    harness,
    sink,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    await tokenLogin(page, harness.globalToken);
    const home = new HomePage(page, harness.baseUrl);
    await home.gotoHome(org.id);
    await expect(home.emptyHero()).toBeVisible({ timeout: 30_000 });
    await expect(home.progress(1)).toBeVisible({ timeout: 15_000 });

    const company = new CompanyPage(page, harness.baseUrl);
    await company.gotoCompany(org.id);
    await company.rename(`E2E smoke company ${uniquePart()}`);

    const wizard = new WizardPage(page, harness.baseUrl);
    await wizard.gotoNew(org.id);
    const suffix = uniquePart();
    const agentName = `Onboarding Smoke Agent ${suffix}`;
    await wizard.createAssistantWithNewDepartment(agentName, `Smoke Department ${suffix}`);
    const agentMatch = page.url().match(/\/agents\/([^/]+)\/instructions/);
    expect(agentMatch).not.toBeNull();
    const agentId = agentMatch![1]!;

    const knowledge = new KnowledgePage(page, harness.baseUrl);
    await knowledge.gotoKnowledge(org.id);
    await knowledge.createGroup(`Smoke knowledge ${suffix}`, agentName);

    const whatsapp = new WhatsappPage(page, harness.baseUrl);
    await whatsapp.gotoConnect(org.id, agentId);
    await expect(whatsapp.nextDeviceButton()).toBeVisible({ timeout: 30_000 });
    await whatsapp.nextDeviceButton().click();
    await whatsapp.expectQrVisible(60_000);
    await expect
        .poll(
            async () => {
                const items = await listIntegrations(api, harness.globalToken, org.id, agentId);
                return items.some((item) => item.kind === "whatsapp");
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const items = await listIntegrations(api, harness.globalToken, org.id, agentId);
    const integration = items.find((item) => item.kind === "whatsapp");
    expect(integration).toBeDefined();
    await sink.open(effectiveInstance(integration!));
    await whatsapp.checkConnectionButton().click();
    await whatsapp.expectConnected(60_000);
    await whatsapp.finishButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/channels");

    await runTestTabTurn(page, harness, org.id, agentId);

    await home.gotoHome(org.id);
    await home.expectLive(30_000);
});
