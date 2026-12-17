import { randomUUID } from "node:crypto";
import { expect, test, userForRole, type E2eHarness, type E2eOrg, type SinkClient } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    createAgent,
    createDepartment,
    createIntegration,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { ConversationPage } from "../pages/conversation";

const OPERATOR_ACTOR = "user:usr_e2e_operator";

interface ConversationListPage {
    items: Array<JsonRecord & { status?: string; assignee_id?: string | null; version?: number }>;
}

interface SeededConversation {
    conversationId: string;
    seedText: string;
}

async function listConversations(org: E2eOrg): Promise<ConversationListPage["items"]> {
    const page = await org.api.request<ConversationListPage>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?limit=200`,
        org.token,
    );
    return page.items;
}

async function seedConversation(deps: {
    org: E2eOrg;
    harness: E2eHarness;
    sink: SinkClient;
}): Promise<SeededConversation> {
    const { org, harness, sink } = deps;
    const suffix = randomUUID().slice(0, 8);
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Rbac Dept ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [OPERATOR_ACTOR]);
    const agent = await createAgent(org.api, org.token, org.id, {
        name: `Rbac Agent ${suffix}`,
        slug: `e2e-rbac-agent-${suffix}`,
        departmentId: department.id,
    });
    const instance = `e2e-rbac-${suffix}`;
    const integration = await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/json",
                "if-match": String(integration.version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    const beforeIds = new Set((await listConversations(org)).map((item) => item.id));
    const digits = randomUUID().replace(/\D/g, "").padEnd(11, "0").slice(0, 11);
    const seedText = `rbac seed ${suffix}`;
    await sink.inbound.text(instance, {
        text: seedText,
        jid: `55${digits}@s.whatsapp.net`,
        pushName: `Rbac Contact ${suffix}`,
    });
    let conversationId = "";
    await expect
        .poll(
            async () => {
                const found = (await listConversations(org)).find((item) => !beforeIds.has(item.id));
                conversationId = found?.id ?? "";
                return found !== undefined;
            },
            { timeout: 60_000 },
        )
        .toBe(true);
    return { conversationId, seedText };
}

async function messageCount(org: E2eOrg, conversationId: string): Promise<number> {
    const messages = await org.api.request<{ items: unknown[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages?limit=200`,
        org.token,
    );
    return messages.items.length;
}

async function settledMessageCount(org: E2eOrg, conversationId: string): Promise<number> {
    let last = -1;
    let stable = 0;
    await expect
        .poll(
            async () => {
                const count = await messageCount(org, conversationId);
                if (count === last) {
                    stable += 1;
                } else {
                    last = count;
                    stable = 0;
                }
                return stable;
            },
            { timeout: 30_000 },
        )
        .toBeGreaterThanOrEqual(2);
    return last;
}

function takeoverButton(page: ConversationPage["page"]) {
    return page.getByRole("button", { name: t("conversation.stripAiAction") });
}

async function expectSeedVisible(page: ConversationPage["page"], seedText: string): Promise<void> {
    const history = page.getByRole("list", { name: t("conversation.historyLabel") });
    await expect(history.getByText(seedText, { exact: true })).toBeVisible({ timeout: 30_000 });
}

function assignDialogResponsible(page: ConversationPage["page"]) {
    return page
        .getByRole("dialog", { name: t("conversation.assignTitle") })
        .getByLabel(t("conversation.assignResponsible"), { exact: true });
}

async function openMoreActions(page: ConversationPage["page"]): Promise<void> {
    await page.getByRole("button", { name: t("conversation.moreActions") }).click();
    await expect(page.getByRole("menuitem", { name: t("conversation.markAsRead") })).toBeVisible({
        timeout: 15_000,
    });
}

test("[AUTH-06] viewer reads but cannot reply, take over or administer", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const seeded = await seedConversation({ org, harness, sink });
    const context = await loginAs("viewer");
    const page = await context.newPage();
    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, seeded.conversationId);
    await expectSeedVisible(page, seeded.seedText);
    await expect(takeoverButton(page)).toHaveCount(0);
    await expect(conversation.composer()).toBeDisabled({ timeout: 15_000 });
    await openMoreActions(page);
    await expect(page.getByRole("menuitem", { name: t("conversation.assign") })).toHaveCount(0);
    await expect(page.getByRole("menuitem", { name: t("conversation.close") })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/agents/new`);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/operacao`);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
});

test("[AUTH-06] operator writes and self-assigns but cannot administer @smoke", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const seeded = await seedConversation({ org, harness, sink });
    const context = await loginAs("operator");
    const page = await context.newPage();
    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, seeded.conversationId);
    await expectSeedVisible(page, seeded.seedText);
    await expect(takeoverButton(page)).toBeVisible({ timeout: 15_000 });
    await expect(conversation.composer()).toBeEnabled({ timeout: 15_000 });
    await openMoreActions(page);
    await expect(page.getByRole("menuitem", { name: t("conversation.assign") })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: t("conversation.close") })).toBeVisible();
    await page.getByRole("menuitem", { name: t("conversation.assign") }).click();
    const responsible = assignDialogResponsible(page);
    await expect(responsible).toBeVisible({ timeout: 15_000 });
    await expect.poll(async () => responsible.locator("option").count(), { timeout: 15_000 }).toBe(2);
    await page.getByRole("button", { name: t("conversation.cancelAction") }).click();
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/agents/new`);
    await expect(page.getByRole("heading", { name: t("agentWizard.pageTitle") })).toBeVisible({
        timeout: 30_000,
    });
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/operacao`);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
});

test("[AUTH-06] manager assigns others but cannot administer", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const seeded = await seedConversation({ org, harness, sink });
    const context = await loginAs("manager");
    const page = await context.newPage();
    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, seeded.conversationId);
    await expectSeedVisible(page, seeded.seedText);
    await expect(takeoverButton(page)).toBeVisible({ timeout: 15_000 });
    await openMoreActions(page);
    await page.getByRole("menuitem", { name: t("conversation.assign") }).click();
    const responsible = assignDialogResponsible(page);
    await expect(
        responsible.locator(`option[value="${OPERATOR_ACTOR}"]`),
    ).toHaveCount(1, { timeout: 15_000 });
    await page.getByRole("button", { name: t("conversation.cancelAction") }).click();
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/operacao`);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
});

test("[AUTH-06] admin administers and writes", async ({ harness, org, sink, loginAs }) => {
    const seeded = await seedConversation({ org, harness, sink });
    const context = await loginAs("admin");
    const page = await context.newPage();
    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, seeded.conversationId);
    await expectSeedVisible(page, seeded.seedText);
    await expect(takeoverButton(page)).toBeVisible({ timeout: 15_000 });
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/operacao`);
    await expect(page.getByRole("heading", { name: t("diagnostics.pageTitle") })).toBeVisible({
        timeout: 30_000,
    });
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/agents/new`);
    await expect(page.getByRole("heading", { name: t("agentWizard.pageTitle") })).toBeVisible({
        timeout: 30_000,
    });
});

test("[AUTH-06] typed viewer JWT sees the takeover action but the server refuses the write", async ({
    page,
    harness,
    org,
    sink,
    identity,
    tokenLogin,
}) => {
    const seeded = await seedConversation({ org, harness, sink });
    const viewerJwt = await identity.mint(userForRole("viewer", org.tenant), {
        org_id: org.tenant,
        roles: ["viewer"],
    });
    await tokenLogin(page, viewerJwt);
    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, seeded.conversationId);
    await expectSeedVisible(page, seeded.seedText);
    await expect(takeoverButton(page)).toBeVisible({ timeout: 15_000 });

    const beforeCount = await settledMessageCount(org, seeded.conversationId);
    const before = (await listConversations(org)).find((item) => item.id === seeded.conversationId);
    await expect(
        org.api.request(
            "POST",
            `/admin/v1/orgs/${org.id}/conversations/${seeded.conversationId}/assign`,
            viewerJwt,
            { actor_id: "user:usr_e2e_viewer" },
        ),
    ).rejects.toMatchObject({ status: 403 });
    expect(await messageCount(org, seeded.conversationId)).toBe(beforeCount);
    const after = (await listConversations(org)).find((item) => item.id === seeded.conversationId);
    expect(after?.assignee_id ?? null).toBe(before?.assignee_id ?? null);
    expect(after?.version ?? null).toBe(before?.version ?? null);
});
