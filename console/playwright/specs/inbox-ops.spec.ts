import type { Page } from "@playwright/test";
import { expect, test, userForRole, type E2eOrg, type IdentityClient, uniquePart } from "../fixtures";
import { t } from "../fixtures/i18n";
import { newTestConversation, sendCustomerMessageViaApi } from "../fixtures/conversations";
import { enabledToolsBody } from "../fixtures/agents";
import {
    createAgent,
    createDepartment,
    createDepartmentInvite,
    createIntegration,
    createOrgToken,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import {
    AssignDialogPage,
    ConversationOpsPage,
    InboxOpsPage,
    InviteRailPage,
    TestTabOpsPage,
} from "../pages/inbox-ops";
import { ShellPage } from "../pages/shell";
import type { ApiClient } from "../harness/api";

interface SeededOps {
    agent: JsonRecord;
    agentName: string;
    handoffDepartment: JsonRecord;
    handoffDepartmentName: string;
    operatorSub: string;
    operatorName: string;
    managerSub: string;
    orgToken: string;
}

interface ConversationDetail {
    id: string;
    status: string;
    assignee_id: string | null;
    version: number;
}

async function seedOps(org: E2eOrg): Promise<SeededOps> {
    const suffix = uniquePart();
    const operatorSub = `usr_inbo_${suffix}`;
    const managerSub = `usr_inbm_${suffix}`;
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Inbox Ops ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [
        `user:${operatorSub}`,
        `user:${managerSub}`,
    ]);
    const handoffDepartmentName = `Inbox Ops Handoff ${suffix}`;
    const handoffDepartment = await createDepartment(org.api, org.token, org.id, {
        name: handoffDepartmentName,
    });
    await setDepartmentMembers(org.api, org.token, org.id, handoffDepartment.id, [
        `user:${operatorSub}`,
        `user:${managerSub}`,
    ]);
    const agentName = `Inbox Ops Agent ${suffix}`;
    const agent = await createAgent(org.api, org.token, org.id, {
        name: agentName,
        slug: `e2e-inbo-${suffix}`,
        departmentId: department.id,
        handoffDepartmentId: handoffDepartment.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        enabledToolsBody(agentName),
    );
    const created = await createOrgToken(org.api, org.token, org.id, { label: `inbo-${suffix}` });
    return {
        agent,
        agentName,
        handoffDepartment,
        handoffDepartmentName,
        operatorSub,
        operatorName: `E2E Ops Operator ${suffix}`,
        managerSub,
        orgToken: created.value,
    };
}

async function operatorTokenFor(identity: IdentityClient, org: E2eOrg, seeded: SeededOps): Promise<string> {
    return identity.mint(
        userForRole("operator", org.tenant, { sub: seeded.operatorSub, name: seeded.operatorName }),
        { org_id: org.tenant, roles: ["operator"] },
    );
}

async function getDetail(
    api: ApiClient,
    token: string,
    orgId: string,
    conversationId: string,
): Promise<ConversationDetail> {
    return api.request<ConversationDetail>(
        "GET",
        `/admin/v1/orgs/${orgId}/conversations/${conversationId}`,
        token,
    );
}

async function expectDetail(
    api: ApiClient,
    token: string,
    orgId: string,
    conversationId: string,
    status: string,
    assigneeId: string | null,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const detail = await getDetail(api, token, orgId, conversationId);
                return `${detail.status}|${detail.assignee_id ?? ""}`;
            },
            { timeout: 30_000 },
        )
        .toBe(`${status}|${assigneeId ?? ""}`);
}

async function sendCustomerStubReply(
    page: Page,
    testTab: TestTabOpsPage,
    marker: string,
): Promise<string> {
    const id = await newTestConversation(page, testTab);
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);
    return id;
}

async function transferViaTestTab(testTab: TestTabOpsPage, marker: string): Promise<void> {
    await testTab.sendMessage(`E2E:TRANSFER ${marker}`);
    await testTab.expectTransferred(30_000);
}

async function transferWithPreview(
    testTab: TestTabOpsPage,
    baseUrl: string,
    orgId: string,
    seeded: SeededOps,
    conversationId: string,
    previewMarker: string,
): Promise<string> {
    await transferViaTestTab(testTab, previewMarker);
    await sendCustomerMessageViaApi(baseUrl, orgId, seeded, conversationId, previewMarker);
    return previewMarker;
}

async function closeViaApi(
    baseUrl: string,
    api: ApiClient,
    token: string,
    orgId: string,
    conversationId: string,
): Promise<void> {
    const detail = await getDetail(api, token, orgId, conversationId);
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${orgId}/conversations/${conversationId}/close`,
        {
            method: "POST",
            headers: { authorization: `Bearer ${token}`, "if-match": String(detail.version) },
            signal: AbortSignal.timeout(30_000),
        },
    );
    const body = await response.text();
    expect(response.status, body).toBe(200);
}

async function takeOver(
    page: Page,
    baseUrl: string,
    orgId: string,
    conversationId: string,
): Promise<ConversationOpsPage> {
    const conversation = new ConversationOpsPage(page, baseUrl);
    await conversation.goto(orgId, conversationId);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();
    return conversation;
}

async function expectPreviewCount(
    inbox: InboxOpsPage,
    previewText: string,
    expected: number,
): Promise<void> {
    await expect
        .poll(() => inbox.itemByPreview(previewText).count(), { timeout: 30_000 })
        .toBe(expected);
}

async function applyClosedStatusFilter(inbox: InboxOpsPage, statusChip: string): Promise<void> {
    await inbox.filtersButton().click();
    await expect(inbox.filterPanel()).toBeVisible({ timeout: 15_000 });
    await inbox.filterSelect("inbox.filterStatus").selectOption({ value: "open" });
    await inbox.filterSelect("inbox.filterStatus").selectOption({ value: "closed" });
    await inbox.closeFilterPanel();
    await expect(inbox.removeFilterButton(statusChip)).toBeVisible({ timeout: 30_000 });
}

test("[INB-02] All, Queue, Mine and Closed scopes plus the rail department filter", async ({
    page,
    harness,
    org,
    identity,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    const operatorToken = await operatorTokenFor(identity, org, seeded);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);

    const aiMarker = `inb02 ai ${uniquePart()}`;
    await sendCustomerStubReply(page, testTab, aiMarker);

    const queueId = await newTestConversation(page, testTab);
    const queuePreview = await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        queueId,
        `inb02 queue ${uniquePart()}`,
    );

    const mineId = await newTestConversation(page, testTab);
    await transferViaTestTab(testTab, `inb02 mine ${uniquePart()}`);

    const mineMarker = `inb02 mine reply ${uniquePart()}`;
    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    const conversation = await takeOver(operatorPage, harness.baseUrl, org.id, mineId);
    await conversation.send(mineMarker);
    await conversation.expectMessageVisible(mineMarker, 30_000);

    const closedId = await newTestConversation(page, testTab);
    await transferViaTestTab(testTab, `inb02 closed ${uniquePart()}`);
    await takeOver(operatorPage, harness.baseUrl, org.id, closedId);
    const closedMarker = `inb02 closed last ${uniquePart()}`;
    await sendCustomerMessageViaApi(harness.baseUrl, org.id, seeded, closedId, closedMarker);
    await closeViaApi(harness.baseUrl, org.api, operatorToken, org.id, closedId);
    await expectDetail(org.api, operatorToken, org.id, closedId, "closed", `user:${seeded.operatorSub}`);
    expect(queueId).toBeTruthy();

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(`Stub reply: ${aiMarker}`, 30_000);
    await expect(
        inbox.groupRegion("inbox.groupWaiting").getByText(queuePreview),
    ).toBeVisible({ timeout: 30_000 });
    await expect(
        inbox.groupRegion("inbox.groupMine").getByText(mineMarker),
    ).toBeVisible({ timeout: 30_000 });
    await expect(inbox.closedTodayLink(1)).toBeVisible({ timeout: 30_000 });
    await inbox.expectTabCount(t("inbox.presetQueueShort"), 1);
    await inbox.expectTabCount(t("inbox.presetMineShort"), 1);
    await inbox.expectTabCount(t("inbox.presetClosedShort"), 1);

    await inbox.openScope(t("inbox.presetQueueShort"));
    await expectPreviewCount(inbox, queuePreview, 1);
    await expectPreviewCount(inbox, `Stub reply: ${aiMarker}`, 0);
    await expectPreviewCount(inbox, mineMarker, 0);

    await inbox.openScope(t("inbox.presetMineShort"));
    await expectPreviewCount(inbox, mineMarker, 1);
    await expectPreviewCount(inbox, queuePreview, 0);

    await inbox.openScope(t("inbox.presetClosedShort"));
    await expectPreviewCount(inbox, closedMarker, 1);
    await expectPreviewCount(inbox, `Stub reply: ${aiMarker}`, 0);

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.departmentRailLink(seeded.handoffDepartmentName).click();
    await expect
        .poll(() => operatorPage.url(), { timeout: 30_000 })
        .toContain(`department=${seeded.handoffDepartment.id}`);
    await inbox.reloadSettled();
    await expect(
        operatorPage.getByRole("heading", { name: seeded.handoffDepartmentName }),
    ).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(queuePreview, 30_000);
    await expectPreviewCount(inbox, `Stub reply: ${aiMarker}`, 0);
    await inbox.backToAllDepartmentsButton().click();
    await expect
        .poll(() => operatorPage.url(), { timeout: 30_000 })
        .not.toContain("department=");
    await inbox.reloadSettled();
    await expect(
        operatorPage.getByRole("heading", { name: t("inbox.pageTitle") }),
    ).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(`Stub reply: ${aiMarker}`, 30_000);
});

test("[INB-03] search, filter drawer and removable chips", async ({
    page,
    harness,
    org,
    sink,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const alphaMarker = `inb03 alpha ${uniquePart()}`;
    const betaMarker = `inb03 beta ${uniquePart()}`;
    await sendCustomerStubReply(page, testTab, alphaMarker);
    await sendCustomerStubReply(page, testTab, betaMarker);

    const contactSuffix = uniquePart();
    const contactName = `Searchable Contact ${contactSuffix}`;
    const sinkText = `inb03 sink ${contactSuffix}`;
    const instance = `e2e-inb03-${contactSuffix}`;
    const integration = await createIntegration(org.api, org.token, org.id, seeded.agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${seeded.agent.id}/integrations/${integration.id}/whatsapp/qrcode`,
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
    const jidDigits = contactSuffix
        .split("")
        .map((char) => String(Number.parseInt(char, 16)))
        .join("");
    await sink.inbound.text(instance, {
        text: sinkText,
        jid: `5511${jidDigits}@s.whatsapp.net`,
        pushName: contactName,
    });

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    await inbox.gotoWithReplay(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(`Stub reply: ${alphaMarker}`, 30_000);
    await inbox.expectPreviewVisible(`Stub reply: ${betaMarker}`, 30_000);
    await inbox.expectPreviewVisible(`Stub reply: ${sinkText}`, 30_000);

    await inbox.searchField().fill(contactName);
    await inbox.openScope(t("inbox.presetQueueShort"), true);
    await inbox.openScope(t("inbox.presetAllShort"), true);
    await expect
        .poll(() => inbox.preview(`Stub reply: ${sinkText}`).count(), { timeout: 30_000 })
        .toBe(1);
    await inbox.expectPreviewWithRefetch(`Stub reply: ${alphaMarker}`, 0);
    await inbox.expectPreviewWithRefetch(`Stub reply: ${betaMarker}`, 0);

    const missing = `inb03 missing ${uniquePart()}`;
    await inbox.searchField().fill(missing);
    await inbox.openScope(t("inbox.presetQueueShort"), true);
    await inbox.openScope(t("inbox.presetAllShort"), true);
    await inbox.expectEmptySearchWithRefetch(missing);
    await inbox
        .noResultsRegion()
        .getByRole("button", { name: t("inbox.clearFilters") })
        .click();
    await inbox.expectPreviewWithRefetch(`Stub reply: ${alphaMarker}`, 1);
    await inbox.expectPreviewWithRefetch(`Stub reply: ${betaMarker}`, 1);
    await inbox.expectPreviewVisibleWithRefetch(`Stub reply: ${sinkText}`, 30_000);

    const statusChip = `${t("inbox.filterStatus")}: ${t("inbox.filterStatusClosed")}`;
    await applyClosedStatusFilter(inbox, statusChip);
    await expect
        .poll(
            async () => {
                if ((await inbox.itemByPreview(`Stub reply: ${alphaMarker}`).count()) === 0) {
                    return 0;
                }
                await applyClosedStatusFilter(inbox, statusChip);
                return inbox.itemByPreview(`Stub reply: ${alphaMarker}`).count();
            },
            { timeout: 30_000 },
        )
        .toBe(0);
    await inbox.removeFilterButton(statusChip).click();
    await inbox.expectPreviewWithRefetch(`Stub reply: ${alphaMarker}`, 1);

    await operatorPage.setViewportSize({ width: 390, height: 844 });
    await inbox.gotoWithReplay(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.filtersButton().click();
    const drawer = operatorPage.getByRole("dialog", { name: t("inbox.filters") });
    await expect(drawer).toBeVisible({ timeout: 15_000 });
    await drawer.getByLabel(t("inbox.filterChannel")).selectOption({ value: "whatsapp" });
    await drawer.getByLabel(t("inbox.filterDepartment")).selectOption({ value: "all" });
    await drawer.getByLabel(t("inbox.filterStatus")).selectOption({ value: "all" });
    await drawer.getByRole("button", { name: t("inbox.applyFilters") }).click();
    await expect(drawer).toBeHidden({ timeout: 15_000 });
    const channelChip = `${t("inbox.filterChannel")}: ${t("inbox.channelWhatsapp")}`;
    await expect(inbox.removeFilterButton(channelChip)).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewWithRefetch(`Stub reply: ${alphaMarker}`, 0);
    await inbox.expectPreviewVisibleWithRefetch(`Stub reply: ${sinkText}`, 30_000);
    await inbox.removeFilterButton(channelChip).click();
    await inbox.expectPreviewWithRefetch(`Stub reply: ${alphaMarker}`, 1);
    await inbox.expectPreviewWithRefetch(`Stub reply: ${betaMarker}`, 1);
});

test("[INB-08] a manager assigns to an operator, leaving and unassigning return to the queue", async ({
    page,
    harness,
    org,
    identity,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    const operatorToken = await operatorTokenFor(identity, org, seeded);
    const operatorActor = `user:${seeded.operatorSub}`;
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    const queuePreview = await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        conversationId,
        `inb08 queue ${uniquePart()}`,
    );
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", null);

    const managerContext = await loginAs("manager", {
        sub: seeded.managerSub,
        name: `E2E Ops Manager ${seeded.managerSub}`,
    });
    const managerPage = await managerContext.newPage();
    const managerInbox = new InboxOpsPage(managerPage, harness.baseUrl);
    await managerInbox.goto(org.id);
    await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await expect(
        managerInbox.groupRegion("inbox.groupWaiting").getByText(queuePreview),
    ).toBeVisible({ timeout: 30_000 });

    await managerInbox.rightClickByPreview(queuePreview);
    await managerInbox.contextMenuItem(t("conversation.assign")).click();
    await new AssignDialogPage(managerPage).assignTo(operatorActor);
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", operatorActor);

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const operatorInbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    await operatorInbox.goto(org.id);
    await expect(operatorInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await operatorInbox.openScope(t("inbox.presetMineShort"));
    await expectPreviewCount(operatorInbox, queuePreview, 1);

    await operatorInbox.rightClickByPreview(queuePreview);
    await operatorInbox.contextMenuItem(t("inbox.contextUnassign")).click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", null);
    await operatorInbox.openScope(t("inbox.presetQueueShort"));
    await expectPreviewCount(operatorInbox, queuePreview, 1);
    await operatorInbox.openScope(t("inbox.presetMineShort"));
    await expectPreviewCount(operatorInbox, queuePreview, 0);

    await managerInbox.goto(org.id);
    await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await managerInbox.openScope(t("inbox.presetQueueShort"));
    await expectPreviewCount(managerInbox, queuePreview, 1);
    await managerInbox.rightClickByPreview(queuePreview);
    await managerInbox.contextMenuItem(t("conversation.assign")).click();
    await new AssignDialogPage(managerPage).assignTo(operatorActor);
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", operatorActor);

    await managerInbox.goto(org.id);
    await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await managerInbox.rightClickByPreview(queuePreview);
    await managerInbox.contextMenuItem(t("conversation.assign")).click();
    await new AssignDialogPage(managerPage).unassign();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", null);

    await managerInbox.goto(org.id);
    await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await managerInbox.openScope(t("inbox.presetQueueShort"));
    await expectPreviewCount(managerInbox, queuePreview, 1);
});

test("[INB-10] closing leaves Mine for Closed, manual reopen, send-and-reopen and the test-tab notice @smoke", async ({
    page,
    harness,
    org,
    identity,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    const operatorToken = await operatorTokenFor(identity, org, seeded);
    const operatorActor = `user:${seeded.operatorSub}`;
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    const queuePreview = await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        conversationId,
        `inb10 queue ${uniquePart()}`,
    );

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    const conversation = await takeOver(operatorPage, harness.baseUrl, org.id, conversationId);

    await conversation.closeConversation();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "closed", operatorActor);
    await expect(conversation.composer()).toBeEnabled({ timeout: 15_000 });
    await expect(conversation.composer()).toHaveAttribute(
        "placeholder",
        t("conversation.composerReopenPlaceholder"),
    );
    await expect(conversation.reopenHint()).toBeVisible({ timeout: 15_000 });
    await expect(conversation.sendAndReopenButton()).toBeVisible({ timeout: 15_000 });

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.openScope(t("inbox.presetMineShort"));
    await inbox.expectTabCount(t("inbox.presetMineShort"), 0);
    await expectPreviewCount(inbox, queuePreview, 0);
    await inbox.openScope(t("inbox.presetClosedShort"));
    await expectPreviewCount(inbox, queuePreview, 1);

    await conversation.goto(org.id, conversationId);
    await expect(conversation.reopenButton()).toBeVisible({ timeout: 30_000 });
    await conversation.reopenButton().click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "open", null);
    await expect(conversation.stripAiTitle(seeded.agentName)).toBeVisible({ timeout: 30_000 });

    await conversation.closeConversation();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "closed", null);
    const reopenMarker = `inb10 send reopen ${uniquePart()}`;
    await conversation.composer().fill(reopenMarker);
    await conversation.sendAndReopenButton().click();
    await expect(conversation.reopenedAnnouncement()).toBeVisible({ timeout: 30_000 });
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", operatorActor);
    await conversation.expectMessageVisible(reopenMarker, 30_000);

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.openScope(t("inbox.presetMineShort"));
    await expectPreviewCount(inbox, reopenMarker, 1);

    await conversation.goto(org.id, conversationId);
    await conversation.closeConversation();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "closed", operatorActor);

    await page.reload();
    await expect(testTab.composer()).toBeEnabled({ timeout: 30_000 });
    const customerMarker = `inb10 customer back ${uniquePart()}`;
    await testTab.sendMessage(customerMarker);
    await expect(testTab.reopenedNotice()).toBeVisible({ timeout: 30_000 });
    await expect(testTab.logRegion().getByText(customerMarker)).toBeVisible({ timeout: 30_000 });
    await expect(
        testTab
            .logRegion()
            .getByText("Based on the tool result: Conversation transferred to the human team.")
            .last(),
    ).toBeVisible({ timeout: 30_000 });
    await expectDetail(org.api, operatorToken, org.id, conversationId, "open", null);
});

test("[INB-11] right-click menu actions per state and role", async ({
    page,
    harness,
    org,
    identity,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    const operatorToken = await operatorTokenFor(identity, org, seeded);
    const operatorActor = `user:${seeded.operatorSub}`;
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const aiMarker = `inb11 ai ${uniquePart()}`;
    const conversationId = await sendCustomerStubReply(page, testTab, aiMarker);
    const aiPreview = `Stub reply: ${aiMarker}`;

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });

    await inbox.rightClickByPreview(aiPreview);
    await inbox.expectContextMenuLabels([
        t("conversation.takeover"),
        t("conversation.assign"),
        t("conversation.close"),
    ]);
    await inbox.contextMenuItem(t("conversation.takeover")).click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "transferred", operatorActor);

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.rightClickByPreview(aiPreview);
    await inbox.expectContextMenuLabels([
        t("conversation.handback"),
        t("conversation.assign"),
        t("inbox.contextUnassign"),
        t("conversation.close"),
    ]);
    await inbox.contextMenuItem(t("conversation.handback")).click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "open", null);

    await page.reload();
    await expect(testTab.composer()).toBeEnabled({ timeout: 30_000 });
    const queuePreview = await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        conversationId,
        `inb11 queue ${uniquePart()}`,
    );

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.rightClickByPreview(queuePreview);
    await inbox.expectContextMenuLabels([
        t("conversation.takeover"),
        t("conversation.assign"),
        t("conversation.close"),
    ]);
    await inbox.pressEscape();

    const viewerContext = await loginAs("viewer");
    const viewerPage = await viewerContext.newPage();
    const viewerInbox = new InboxOpsPage(viewerPage, harness.baseUrl);
    await viewerInbox.goto(org.id);
    await expect(viewerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await viewerInbox.rightClickByPreview(queuePreview);
    await viewerInbox.expectNoContextMenu();

    await takeOver(operatorPage, harness.baseUrl, org.id, conversationId);

    const managerContext = await loginAs("manager", {
        sub: seeded.managerSub,
        name: `E2E Ops Manager ${seeded.managerSub}`,
    });
    const managerPage = await managerContext.newPage();
    const managerInbox = new InboxOpsPage(managerPage, harness.baseUrl);
    await managerInbox.goto(org.id);
    await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await managerInbox.rightClickByPreview(queuePreview);
    await managerInbox.expectContextMenuLabels([
        t("conversation.handback"),
        t("conversation.assign"),
        t("conversation.close"),
    ]);
    await managerInbox.pressEscape();

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.rightClickByPreview(queuePreview);
    await inbox.contextMenuItem(t("conversation.close")).click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "closed", operatorActor);

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.openScope(t("inbox.presetClosedShort"));
    await expectPreviewCount(inbox, queuePreview, 1);
    await inbox.rightClickByPreview(queuePreview);
    await inbox.expectContextMenuLabels([t("conversation.reopen")]);
    await inbox.contextMenuItem(t("conversation.reopen")).click();
    await expectDetail(org.api, operatorToken, org.id, conversationId, "open", null);
});

test("[INB-14] hovering a queued row and clicking Take over at its center or top edge assigns it to the operator", async ({
    page,
    harness,
    org,
    identity,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedOps(org);
    const operatorToken = await operatorTokenFor(identity, org, seeded);
    const operatorActor = `user:${seeded.operatorSub}`;
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabOpsPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);

    const centerId = await newTestConversation(page, testTab);
    await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        centerId,
        `inb14 center ${uniquePart()}`,
    );
    const topId = await newTestConversation(page, testTab);
    await transferWithPreview(
        testTab,
        harness.baseUrl,
        org.id,
        seeded,
        topId,
        `inb14 top ${uniquePart()}`,
    );

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxOpsPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });

    const rowFor = (conversationId: string) =>
        operatorPage.locator(`li.poph-conv-item[data-conversation-id="${conversationId}"]`);
    const expectTakenOver = async (conversationId: string): Promise<void> => {
        await expectDetail(
            org.api,
            operatorToken,
            org.id,
            conversationId,
            "transferred",
            operatorActor,
        );
        await expect(
            operatorPage.locator(
                `.poph-inbox-group--mine li.poph-conv-item[data-conversation-id="${conversationId}"]`,
            ),
        ).toBeVisible({ timeout: 30_000 });
        await expect(
            operatorPage.locator(
                `.poph-inbox-group--queue li.poph-conv-item[data-conversation-id="${conversationId}"]`,
            ),
        ).toHaveCount(0);
        await expect(
            operatorPage.getByRole("alert").filter({ hasText: t("inbox.assumeFailed") }),
        ).toHaveCount(0);
    };

    const centerRow = rowFor(centerId);
    await expect(centerRow).toBeVisible({ timeout: 30_000 });
    const centerButton = centerRow.getByRole("button", { name: t("inbox.assume") });
    await centerRow.hover();
    await expect(centerButton).toBeVisible({ timeout: 15_000 });
    await centerButton.click();
    await expectTakenOver(centerId);

    const topRow = rowFor(topId);
    await expect(topRow).toBeVisible({ timeout: 30_000 });
    const topButton = topRow.getByRole("button", { name: t("inbox.assume") });
    await topRow.hover();
    await expect(topButton).toBeVisible({ timeout: 15_000 });
    const box = await topButton.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    await topButton.click({ position: { x: box.width / 2, y: 4 } });
    await expectTakenOver(topId);
});

test("[INB-13] department invites in the guest shell can be accepted and refused", async ({
    harness,
    org,
    identity,
    loginAs,
}) => {
    const suffix = uniquePart();
    const guestSub = `usr_inbg_${suffix}`;
    const guestName = `E2E Ops Guest ${suffix}`;
    const acceptDepartmentName = `Invite Accept Dept ${suffix}`;
    const declineDepartmentName = `Invite Decline Dept ${suffix}`;
    const acceptDepartment = await createDepartment(org.api, org.token, org.id, {
        name: acceptDepartmentName,
    });
    const declineDepartment = await createDepartment(org.api, org.token, org.id, {
        name: declineDepartmentName,
    });
    const managerToken = await identity.mint(
        userForRole("manager", org.tenant, { sub: `usr_inbmgr_${suffix}` }),
        { org_id: org.tenant, roles: ["manager"] },
    );
    await createDepartmentInvite(org.api, managerToken, org.id, acceptDepartment.id, {
        actorId: `user:${guestSub}`,
    });
    await createDepartmentInvite(org.api, managerToken, org.id, declineDepartment.id, {
        actorId: `user:${guestSub}`,
    });
    const guestToken = await identity.mint(
        userForRole("operator", org.tenant, { sub: guestSub, name: guestName }),
        { org_id: org.tenant, roles: ["operator"] },
    );

    interface MembersPage {
        items: Array<{ department_id: string; actor_ids: string[] }>;
    }
    const memberOf = async (departmentId: string): Promise<boolean> => {
        const body = await org.api.request<MembersPage>(
            "GET",
            `/admin/v1/orgs/${org.id}/members`,
            guestToken,
        );
        const group = body.items.find((item) => item.department_id === departmentId);
        return group?.actor_ids.includes(`user:${guestSub}`) ?? false;
    };
    const pendingInvites = async (): Promise<number> => {
        const body = await org.api.request<{ invites: unknown[] }>(
            "GET",
            `/admin/v1/orgs/${org.id}/department-invites`,
            guestToken,
        );
        return body.invites.length;
    };

    const guestContext = await loginAs("operator", { sub: guestSub, name: guestName });
    const guestPage = await guestContext.newPage();
    await new ShellPage(guestPage, harness.baseUrl).gotoOrg(org.id);
    const rail = new InviteRailPage(guestPage, harness.baseUrl);

    await rail.openInvite(acceptDepartmentName);
    await rail.accept(acceptDepartmentName);
    await expect.poll(() => memberOf(acceptDepartment.id), { timeout: 30_000 }).toBe(true);
    await expect.poll(pendingInvites, { timeout: 30_000 }).toBe(1);

    await rail.openInvite(declineDepartmentName);
    await rail.decline(declineDepartmentName);
    await expect.poll(pendingInvites, { timeout: 30_000 }).toBe(0);
    expect(await memberOf(declineDepartment.id)).toBe(false);
});
