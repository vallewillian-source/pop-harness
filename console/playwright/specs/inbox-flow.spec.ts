import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { expect, test, userForRole, type E2eOrg, type LlmClient } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    createAgent,
    createDepartment,
    createOrgToken,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { ConversationFlowPage, InboxFlowPage, TestTabFlowPage, expectBadgeAbove } from "../pages/inbox-flow";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface SeededAgent {
    agent: JsonRecord;
    agentName: string;
    operatorSub: string;
    operatorName: string;
    orgToken: string;
}

const ENABLED_TOOLS = ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"];

function enabledToolsBody(agentName: string): Record<string, unknown> {
    return {
        structured: {
            identity: { name: agentName, role: "", company: "", company_description: "" },
            principles: [],
            scope: { does: "", does_not: "", handoff: { department_id: "", reasons: [] } },
            flow_steps: [],
            tone: {
                language: "en",
                style: "professional",
                emoji_policy: "moderate",
                format: "simple_lists",
                extra_restrictions: "",
            },
            tools: ENABLED_TOOLS.map((name) => ({ name, enabled: true, when_to_use: "" })),
            extra_instructions: "",
        },
    };
}

async function seedAgent(org: E2eOrg): Promise<SeededAgent> {
    const suffix = uniquePart();
    const operatorSub = `usr_inb_${suffix}`;
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Inbox Flow ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [`user:${operatorSub}`]);
    const handoffDepartment = await createDepartment(org.api, org.token, org.id, {
        name: `Inbox Flow People ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, handoffDepartment.id, [
        `user:${operatorSub}`,
    ]);
    const agentName = `Inbox Flow Agent ${suffix}`;
    const agent = await createAgent(org.api, org.token, org.id, {
        name: agentName,
        slug: `e2e-inb-${suffix}`,
        departmentId: department.id,
        handoffDepartmentId: handoffDepartment.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        enabledToolsBody(agentName),
    );
    const created = await createOrgToken(org.api, org.token, org.id, { label: `inb-${suffix}` });
    return {
        agent,
        agentName,
        operatorSub,
        operatorName: `E2E Operator ${suffix}`,
        orgToken: created.value,
    };
}

async function llmRequestsWith(llm: LlmClient, marker: string): Promise<number> {
    const requests = await llm.requests();
    return requests.filter((request) => JSON.stringify(request.messages).includes(marker)).length;
}

async function newTestConversation(page: Page, testTab: TestTabFlowPage): Promise<string> {
    const createdPromise = page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().includes("/test-chat") &&
            response.status() === 201,
        { timeout: 30_000 },
    );
    await testTab.newConversation();
    const body = (await (await createdPromise).json()) as { id: string };
    return body.id;
}

async function assignConversation(
    org: E2eOrg,
    seeded: SeededAgent,
    conversationId: string,
): Promise<void> {
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/assign`,
        org.token,
        { actor_id: `user:${seeded.operatorSub}` },
    );
}

async function sendCustomerMessageViaApi(
    baseUrl: string,
    orgId: string,
    seeded: SeededAgent,
    conversationId: string,
    text: string,
): Promise<void> {
    const form = new FormData();
    form.set("text", text);
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${orgId}/agents/${seeded.agent.id}/test-chat/${conversationId}/messages`,
        {
            method: "POST",
            headers: { authorization: `Bearer ${seeded.orgToken}` },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const streamed = await response.text();
    expect(response.status, streamed).toBe(200);
}

test("[INB-01] new test conversation appears live in the operator inbox and the badge rises @smoke", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    const badgeBaseline = await inbox.navBadgeCount();

    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    await assignConversation(org, seeded, conversationId);
    const marker = `inb01 live ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);

    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(`Stub reply: ${marker}`, 30_000);
    await expectBadgeAbove(operatorPage, harness.baseUrl, badgeBaseline);

    const liveMarker = `inb01 again ${uniquePart()}`;
    await testTab.sendMessage(liveMarker);
    await testTab.expectReplyVisible(`Stub reply: ${liveMarker}`, 30_000);
    await inbox.expectPreviewVisible(`Stub reply: ${liveMarker}`, 30_000);
});

test("[INB-04] E2E:TRANSFER queues the conversation, takeover moves it to Mine and the AI stops answering @smoke", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
    llm,
}) => {
    const seeded = await seedAgent(org);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    const transferMarker = `inb04 transfer ${uniquePart()}`;
    await testTab.sendMessage(`E2E:TRANSFER ${transferMarker}`);
    await testTab.expectTransferred(30_000);
    await expect
        .poll(() => llmRequestsWith(llm, transferMarker), { timeout: 15_000 })
        .toBeGreaterThan(0);

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    const waitingGroup = inbox.groupRegion("inbox.groupWaiting");
    await expect(
        waitingGroup.getByText("Conversation transferred to the human team"),
    ).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            () =>
                inbox
                    .groupRegion("inbox.groupMine")
                    .getByText("Conversation transferred to the human team")
                    .count(),
            { timeout: 15_000 },
        )
        .toBe(0);

    await conversation.goto(org.id, conversationId);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await expect(
        inbox
            .groupRegion("inbox.groupMine")
            .getByText("Conversation transferred to the human team"),
    ).toBeVisible({ timeout: 30_000 });

    const customerMarker = `inb04 after takeover ${uniquePart()}`;
    await sendCustomerMessageViaApi(
        harness.baseUrl,
        org.id,
        seeded,
        conversationId,
        customerMarker,
    );
    expect(await llmRequestsWith(llm, customerMarker)).toBe(0);

    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(customerMarker, 30_000);
    await expect(
        conversation.messageText(`Stub reply: ${customerMarker}`),
    ).toHaveCount(0);
});

test("[INB-05a] the human reply appears in the Test tab history after takeover and the composer locks", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    await testTab.sendMessage(`E2E:TRANSFER inb05a ${uniquePart()}`);
    await testTab.expectTransferred(30_000);

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    const humanReply = `inb05a human reply ${uniquePart()}`;
    await conversation.send(humanReply);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(humanReply, 30_000);

    await page.reload();
    await testTab.expectReplyVisible(humanReply, 30_000);
    await expect(testTab.composer()).toBeDisabled({ timeout: 15_000 });
});

test("[INB-09] handing back to the AI makes the next customer message answered again", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
    llm,
}) => {
    const seeded = await seedAgent(org);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    const firstMarker = `inb09 first ${uniquePart()}`;
    await testTab.sendMessage(firstMarker);
    await testTab.expectReplyVisible(`Stub reply: ${firstMarker}`, 30_000);
    await testTab.sendMessage(`E2E:TRANSFER inb09 ${uniquePart()}`);
    await testTab.expectTransferred(30_000);

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();
    await conversation.handBack();
    await expect(conversation.stripAiTitle(seeded.agentName)).toBeVisible({ timeout: 30_000 });

    await page.reload();
    await testTab.expectReplyVisible(`Stub reply: ${firstMarker}`, 30_000);
    await expect(testTab.transferredBanner()).toBeHidden({ timeout: 15_000 });
    await expect(testTab.composer()).toBeEnabled({ timeout: 15_000 });
    const transferReply =
        "Based on the tool result: Conversation transferred to the human team. Confirm to the customer, in your reply, that a person from the team continues the service. Do not promise a time or deadline for the answer.";
    const repliesBefore = await testTab.replyText(transferReply).count();
    const nextMarker = `inb09 again ${uniquePart()}`;
    await testTab.sendMessage(nextMarker);
    await testTab.expectReplyVisible(nextMarker, 30_000);
    await expect
        .poll(() => llmRequestsWith(llm, nextMarker), { timeout: 30_000 })
        .toBeGreaterThan(0);
    await expect
        .poll(() => testTab.replyText(transferReply).count(), { timeout: 30_000 })
        .toBe(repliesBefore + 1);
});

test("[INB-06] per-conversation drafts survive switching and reading marks reactively", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
    identity,
}) => {
    const seeded = await seedAgent(org);
    const operatorToken = await identity.mint(
        userForRole("operator", org.tenant, {
            sub: seeded.operatorSub,
            name: seeded.operatorName,
        }),
        { org_id: org.tenant, roles: ["operator"] },
    );
    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });

    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const firstConversationId = await newTestConversation(page, testTab);
    await assignConversation(org, seeded, firstConversationId);
    const firstMarker = `inb06 first ${uniquePart()}`;
    await testTab.sendMessage(firstMarker);
    await testTab.expectReplyVisible(`Stub reply: ${firstMarker}`, 30_000);
    const secondConversationId = await newTestConversation(page, testTab);
    await assignConversation(org, seeded, secondConversationId);
    const secondMarker = `inb06 second ${uniquePart()}`;
    await testTab.sendMessage(secondMarker);
    await testTab.expectReplyVisible(`Stub reply: ${secondMarker}`, 30_000);

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.expectPreviewVisible(`Stub reply: ${firstMarker}`, 30_000);
    await inbox.expectPreviewVisible(`Stub reply: ${secondMarker}`, 30_000);

    const firstDraft = `inb06 draft first ${uniquePart()}`;
    const secondDraft = `inb06 draft second ${uniquePart()}`;
    const unreadOfFirst = async (): Promise<number> => {
        const detail = await org.api.request<{ unread?: number }>(
            "GET",
            `/admin/v1/orgs/${org.id}/conversations/${firstConversationId}`,
            operatorToken,
        );
        return detail.unread ?? 0;
    };
    await expect.poll(unreadOfFirst, { timeout: 15_000 }).toBeGreaterThan(0);
    await inbox.openByPreview(`Stub reply: ${firstMarker}`);
    await expect.poll(unreadOfFirst, { timeout: 30_000 }).toBe(0);
    await conversation.composer().fill(firstDraft);

    await inbox.openByPreview(`Stub reply: ${secondMarker}`);
    await expect
        .poll(() => conversation.composer().inputValue(), { timeout: 15_000 })
        .toBe("");
    await conversation.composer().fill(secondDraft);

    await inbox.openByPreview(`Stub reply: ${firstMarker}`);
    await expect
        .poll(() => conversation.composer().inputValue(), { timeout: 15_000 })
        .toBe(firstDraft);
    await inbox.openByPreview(`Stub reply: ${secondMarker}`);
    await expect
        .poll(() => conversation.composer().inputValue(), { timeout: 15_000 })
        .toBe(secondDraft);
    await inbox.openByPreview(`Stub reply: ${firstMarker}`);
    await expect
        .poll(() => conversation.composer().inputValue(), { timeout: 15_000 })
        .toBe(firstDraft);

    await testTab.olderConversationButton().click();
    await testTab.expectReplyVisible(`Stub reply: ${firstMarker}`, 30_000);
    const reactiveMarker = `inb06 reactive ${uniquePart()}`;
    await testTab.sendMessage(reactiveMarker);
    await testTab.expectReplyVisible(`Stub reply: ${reactiveMarker}`, 30_000);
    await expect(
        conversation.historyRegion().getByText(reactiveMarker, { exact: true }),
    ).toBeVisible({ timeout: 15_000 });
    await conversation.expectMessageVisible(`Stub reply: ${reactiveMarker}`, 15_000);
    const humanMarker = `inb06 human ${uniquePart()}`;
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${firstConversationId}/messages`,
        operatorToken,
        {
            text: humanMarker,
            client_message_id: `inb06-${uniquePart()}`,
            author_name: seeded.operatorName,
        },
    );
    await conversation.expectMessageVisible(humanMarker, 15_000);
});

test("[INB-12] right panel shows handling sections and the test tab Why affordance opens the drawer", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    await tokenLogin(page, seeded.orgToken);
    const testTab = new TestTabFlowPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    await newTestConversation(page, testTab);
    const marker = `inb12 why ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);

    await testTab.whyButton().first().click();
    await expect(testTab.whyDrawerTitle()).toBeVisible({ timeout: 15_000 });
    await page
        .getByRole("button", { name: t("agentTestTab.whyCloseAction"), exact: true })
        .click();
    await expect(testTab.whyDrawerTitle()).toBeHidden({ timeout: 15_000 });

    const operatorContext = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await inbox.openByPreview(`Stub reply: ${marker}`);
    await expect(conversation.historyRegion()).toBeVisible({ timeout: 30_000 });
    await expect(conversation.rightPanelRegion()).toBeVisible({ timeout: 30_000 });
    await expect(conversation.panelHeading("conversation.sectionControl")).toBeVisible();
    await expect(conversation.panelHeading("conversation.sectionContact")).toBeVisible();
});
