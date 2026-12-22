import type { BrowserContext, Page } from "@playwright/test";
import { t } from "../../../console/playwright/fixtures/i18n";
import {
    authUserForOrganizations,
    expect,
    test,
    uniquePart,
} from "../fixtures/app";
import { installBotMessageStream } from "../fixtures/bot-stream";

const LOAD_TIMEOUT = 30_000;

type BotSeed = ReturnType<typeof authUserForOrganizations>;
type InstallAuth = (context: BrowserContext, seed: BotSeed) => Promise<unknown>;

function botSeed(org: { tenant: string; name: string }, suffix: string): BotSeed {
    return authUserForOrganizations(
        [{ org_id: org.tenant, name: org.name, roles: ["owner"] }],
        {
            sub: `usr_e2e_bot_${suffix}`,
            name: `E2E Bot ${suffix}`,
            email: `bot-${suffix}@e2e.invalid`,
            password: "e2e-bot-password",
        },
    );
}

async function openBotHistory(
    page: Page,
    org: { id: string },
    seed: BotSeed,
    installAuth: InstallAuth,
    openMobile: (path?: string) => Promise<void>,
): Promise<void> {
    await installAuth(page.context(), seed);
    await openMobile(`/orgs/${org.id}/bot`);
    await expect(page.getByTestId("bot-history-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

function pathnameOf(page: Page): string {
    return new URL(page.url()).pathname;
}

async function startNewThread(page: Page, org: { id: string }): Promise<string> {
    await page.getByTestId("bot-new-conversation").click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/bot/[^/]+$`));
    await expect(page.getByTestId("bot-thread-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("bot-header")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("bot-thread-title")).toHaveText(
        t("assistant.headerTitle"),
    );
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("tab-bot")).toHaveCount(0);
    const headerBox = await page.getByTestId("bot-header").boundingBox();
    expect(headerBox?.height ?? 999).toBeLessThanOrEqual(56);
    const composerBox = await page.getByTestId("bot-thread").boundingBox();
    expect(composerBox?.height ?? 999).toBeLessThanOrEqual(56);
    return decodeURIComponent(pathnameOf(page).split("/").filter(Boolean).pop() ?? "");
}

async function sendChat(page: Page, text: string): Promise<void> {
    await page.getByTestId("bot-composer-input").fill(text);
    await page.getByTestId("bot-send").click();
}

test("[BOT-01] lists assistant threads, streams an answer and keeps the thread in history", async ({
    page,
    org,
    api,
    identity,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const suffix = uniquePart();
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    const seed = botSeed(org, suffix);
    await openBotHistory(page, org, seed, installAuth, openMobile);
    await expect(page.getByTestId("bot-history-empty")).toBeVisible({ timeout: LOAD_TIMEOUT });
    const threadId = await startNewThread(page, org);
    expect(threadId).not.toBe("");
    await sendChat(page, `BOT-01 hello ${suffix}`);
    await expect(page.getByTestId("bot-message-assistant")).toContainText(
        `Stub reply: BOT-01 hello ${suffix}`,
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("bot-message-user")).toContainText(
        `BOT-01 hello ${suffix}`,
    );
    const userToken = await identity.mint(
        {
            sub: seed.sub,
            name: seed.name,
            email: seed.email,
            roles: ["owner"],
            tenant: org.tenant,
        },
        { org_id: org.tenant, roles: ["owner"] },
    );
    const listed = await api.request<{
        items: Array<{ id: string; version: number; title: string }>;
    }>("GET", `/admin/v1/orgs/${org.id}/assistant/threads?limit=50`, userToken);
    const thread = listed.items.find((item) => item.id === threadId);
    expect(thread).toBeDefined();
    const title = `Bot history ${suffix}`;
    const renamed = await fetch(
        `${api.baseUrl}/admin/v1/orgs/${org.id}/assistant/threads/${encodeURIComponent(threadId)}`,
        {
            method: "PATCH",
            headers: {
                authorization: `Bearer ${userToken}`,
                "content-type": "application/json",
                "if-match": String(thread?.version ?? 1),
            },
            body: JSON.stringify({ title }),
            signal: AbortSignal.timeout(LOAD_TIMEOUT),
        },
    );
    expect(renamed.status).toBe(200);
    await page.getByTestId("bot-back").click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/bot`);
    await expect(page.getByTestId(`bot-thread-${threadId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`bot-thread-${threadId}`)).toContainText(title);
    await page.screenshot({ path: testInfo.outputPath(`bot-history-${testInfo.project.name}.png`) });
    await page.reload();
    await expect(page.getByTestId(`bot-thread-${threadId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`bot-thread-${threadId}`)).toContainText(title);
    await page.getByTestId(`bot-thread-${threadId}`).click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/bot/${threadId}`);
    await expect(page.getByTestId("bot-thread-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
});

test("[BOT-02] streams the answer incrementally and cancels with partial text kept", async ({
    page,
    org,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const suffix = uniquePart();
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    const seed = botSeed(org, suffix);
    await openBotHistory(page, org, seed, installAuth, openMobile);
    await startNewThread(page, org);
    const cancelRequest = page.waitForRequest(
        (request) =>
            request.method() === "POST" &&
            /\/assistant\/turns\/[^/]+\/cancel$/.test(request.url()),
        { timeout: LOAD_TIMEOUT },
    );
    await sendChat(page, "E2E:SLOW");
    const answer = page.getByTestId("bot-message-assistant").last();
    await expect(answer).toContainText("Slow", { timeout: LOAD_TIMEOUT });
    const first = (await answer.textContent()) ?? "";
    expect(first).toContain("Slow");
    expect(first).not.toContain("streaming checks.");
    await expect(answer).toContainText("arriving", { timeout: 10_000 });
    const second = (await answer.textContent()) ?? "";
    expect(second.length).toBeGreaterThan(first.length);
    expect(second).not.toContain("streaming checks.");
    await expect(page.getByTestId("bot-send")).toHaveCount(0);
    await page.getByTestId("bot-stop").click();
    await cancelRequest;
    await expect(page.getByTestId("bot-message-system").last()).toContainText(
        t("assistant.stopped"),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("bot-send")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("bot-stop")).toHaveCount(0);
    await expect(answer).toContainText("Slow");
    await expect(answer).not.toContainText("streaming checks.");
});

test("[BOT-03] resource cards open conversations and other resources stay non-actionable", async ({
    page,
    org,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const suffix = uniquePart();
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    const seed = botSeed(org, suffix);
    await openBotHistory(page, org, seed, installAuth, openMobile);
    const threadId = await startNewThread(page, org);
    const conversationId = `conv_bot_${suffix}`;
    const agentRef = `agent_bot_${suffix}`;
    const conversationTitle = `Customer ${suffix}`;
    const agentTitle = `Support Agent ${suffix}`;
    await installBotMessageStream(page, [
        {
            type: "message.start",
            threadId,
            turnId: "turn_resource_1",
            messageId: "message_resource_1",
        },
        { type: "message.text", delta: "# Found resources\n\nOne conversation is ready." },
        {
            type: "message.end",
            turnId: "turn_resource_1",
            state: "done",
            reason: null,
            resources: [
                {
                    kind: "conversation",
                    ref: conversationId,
                    title: conversationTitle,
                    subtitle: "open · whatsapp",
                    meta: "2m",
                },
                { kind: "agent", ref: agentRef, title: agentTitle },
            ],
        },
    ]);
    await sendChat(page, "E2E:resources");
    await expect(page.getByTestId("bot-message-assistant")).toContainText("Found resources", {
        timeout: LOAD_TIMEOUT,
    });
    const conversationCard = page.getByTestId(`bot-resource-conversation-${conversationId}`);
    await expect(conversationCard).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(conversationCard).toContainText(conversationTitle);
    const agentCard = page.getByTestId(`bot-resource-agent-${agentRef}`);
    await expect(agentCard).toBeVisible();
    await expect(agentCard).toContainText(agentTitle);
    await expect(agentCard.getByRole("button")).toHaveCount(0);
    expect(await agentCard.getAttribute("role")).toBeNull();
    const before = pathnameOf(page);
    await agentCard.click();
    expect(pathnameOf(page)).toBe(before);
    await conversationCard.click();
    await expect
        .poll(() => pathnameOf(page), { timeout: 15_000 })
        .toBe(`/orgs/${org.id}/inbox/${conversationId}`);
});

test("[BOT-04] answers ui.request with unavailable immediately and renders no affordance", async ({
    page,
    org,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const suffix = uniquePart();
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    const seed = botSeed(org, suffix);
    await openBotHistory(page, org, seed, installAuth, openMobile);
    await startNewThread(page, org);
    const uiResults: Array<Record<string, unknown>> = [];
    page.on("request", (request) => {
        if (
            request.method() === "POST" &&
            /\/assistant\/turns\/[^/]+\/ui-results$/.test(request.url())
        ) {
            try {
                uiResults.push(request.postDataJSON() as Record<string, unknown>);
            } catch {
                uiResults.push({});
            }
        }
    });
    const sentAt = Date.now();
    await sendChat(page, "E2E:BOT_FILL agents.greeting Hello");
    await expect.poll(() => uiResults.length, { timeout: 5_000 }).toBe(1);
    expect(Date.now() - sentAt).toBeLessThan(5_000);
    const result = uiResults[0];
    expect(result["outcome"]).toBe("unavailable");
    expect(typeof result["call_id"]).toBe("string");
    expect(String(result["call_id"])).not.toBe("");
    expect(Object.keys(result).sort()).toEqual(["call_id", "outcome"]);
    await expect(page.getByTestId("bot-message-assistant")).toContainText(
        "Applied the requested action.",
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("bot-thread-error")).toHaveCount(0);
    await expect(page.getByText(t("assistant.trayTitle"))).toHaveCount(0);
    await expect(page.getByRole("button", { name: /agents\.greeting/ })).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`bot-chat-${testInfo.project.name}.png`) });
});
