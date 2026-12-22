import type { Page } from "@playwright/test";
import { t } from "../../../console/playwright/fixtures/i18n";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { createReactivityWorld } from "../../../console/playwright/harness/reactivity-seed";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    authUserForOrganizations,
    expect,
    test,
    uniquePart,
    type AuthStubSeed,
} from "../fixtures/app";
import { installBotMessageStream } from "../fixtures/bot-stream";

const LOAD_TIMEOUT = 30_000;

interface TrayItem {
    id: string;
    thread_id: string;
    turn_id: string;
    kind: string;
    affordance_id: string | null;
    summary: string;
    diff: string | null;
    risk: string;
    destructive: boolean;
    state: string;
    payload?: unknown;
    error: string | null;
    created_at: number;
    updated_at: number;
    applied_at: number | null;
    version: number;
}

interface AssistantThreadRecord {
    id: string;
    conversation_id: string;
}

function botSeed(org: { tenant: string; name: string }, suffix: string): AuthStubSeed {
    return authUserForOrganizations([{ org_id: org.tenant, name: org.name, roles: ["owner"] }], {
        sub: `usr_e2e_bot_tray_${suffix}`,
        name: `E2E Bot Tray ${suffix}`,
        email: `bot-tray-${suffix}@e2e.invalid`,
        password: "e2e-bot-password",
    });
}

function userOf(seed: AuthStubSeed, org: { tenant: string }) {
    return {
        sub: seed.sub,
        name: seed.name,
        email: seed.email,
        roles: ["owner"],
        tenant: org.tenant,
    };
}

function pathnameOf(page: Page): string {
    return new URL(page.url()).pathname;
}

async function createThread(
    api: ApiClient,
    orgId: string,
    token: string,
): Promise<AssistantThreadRecord> {
    return api.request<AssistantThreadRecord>(
        "POST",
        `/admin/v1/orgs/${orgId}/assistant/threads`,
        token,
        {},
    );
}

async function createTrayItem(
    api: ApiClient,
    orgId: string,
    threadId: string,
    token: string,
    body: Record<string, unknown>,
): Promise<TrayItem> {
    return api.request<TrayItem>(
        "POST",
        `/admin/v1/orgs/${orgId}/assistant/threads/${threadId}/tray`,
        token,
        body,
    );
}

async function listTray(
    api: ApiClient,
    orgId: string,
    threadId: string,
    token: string,
): Promise<TrayItem[]> {
    const page = await api.request<{ items: TrayItem[] }>(
        "GET",
        `/admin/v1/orgs/${orgId}/assistant/threads/${threadId}/tray`,
        token,
    );
    return page.items;
}

async function openThread(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    threadId: string,
): Promise<void> {
    await openMobile(`/orgs/${orgId}/bot/${threadId}`);
    await expect(page.getByTestId("bot-thread-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

test("[BOT-05] tray lists server and desktop-only UI items, approves, dismisses and follows tray.update", async ({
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
    await installAuth(page.context(), seed);
    const user = userOf(seed, org);
    const token = await identity.mint(user, { org_id: org.tenant, roles: ["owner"] });
    const thread = await createThread(api, org.id, token);
    const serverItem = await createTrayItem(api, org.id, thread.id, token, {
        kind: "server",
        summary: `Approve server action ${suffix}`,
        payload: {},
        risk: "R2",
        destructive: false,
    });
    const dismissedItem = await createTrayItem(api, org.id, thread.id, token, {
        kind: "server",
        summary: `Dismiss server action ${suffix}`,
        payload: {},
        risk: "R1",
        destructive: false,
    });
    const uiItem = await createTrayItem(api, org.id, thread.id, token, {
        kind: "ui",
        summary: `Save the greeting ${suffix}`,
        diff: '~ f greeting text "Greeting" ="Hi" (2c)',
        risk: "R1",
        destructive: false,
        affordance_id: "agents.save",
    });

    await openThread(page, openMobile, org.id, thread.id);
    const tray = page.getByTestId("bot-tray");
    await expect(tray).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("bot-tray-count")).toHaveText(
        t("assistant.trayReadyMany", { count: 3 }),
    );
    await page.getByTestId("bot-tray-toggle").click();
    await expect(page.getByTestId("bot-tray-list")).toBeVisible();
    await expect(page.getByTestId(`bot-tray-item-${serverItem.id}`)).toContainText(
        serverItem.summary,
    );
    await expect(page.getByTestId(`bot-tray-approve-${serverItem.id}`)).toBeVisible();
    await expect(page.getByTestId(`bot-tray-dismiss-${serverItem.id}`)).toBeVisible();
    await expect(page.getByTestId(`bot-tray-item-${uiItem.id}`)).toContainText(uiItem.summary);
    await expect(page.getByTestId(`bot-tray-desktop-${uiItem.id}`)).toHaveText(
        "Available on the desktop Console",
    );
    await expect(page.getByTestId(`bot-tray-diff-${uiItem.id}`)).toContainText("Greeting");
    await expect(page.getByTestId(`bot-tray-approve-${uiItem.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`bot-tray-dismiss-${uiItem.id}`)).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`bot-tray-${testInfo.project.name}.png`) });

    const streamedItem = await createTrayItem(api, org.id, thread.id, token, {
        kind: "server",
        summary: `Streamed tray change ${suffix}`,
        payload: {},
        risk: "R2",
        destructive: false,
    });
    const trayNow = await listTray(api, org.id, thread.id, token);
    await installBotMessageStream(page, [
        {
            type: "message.start",
            threadId: thread.id,
            turnId: "turn_tray_1",
            messageId: "message_tray_1",
        },
        { type: "message.text", delta: "Tray refreshed." },
        { type: "tray.update", threadId: thread.id, items: trayNow },
        { type: "message.end", turnId: "turn_tray_1", state: "done", reason: null },
    ]);
    await page.getByTestId("bot-composer-input").fill("E2E:tray");
    await page.getByTestId("bot-send").click();
    await expect(page.getByTestId(`bot-tray-item-${streamedItem.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`bot-tray-item-${streamedItem.id}`)).toContainText(
        streamedItem.summary,
    );

    await page.getByTestId(`bot-tray-dismiss-${dismissedItem.id}`).click();
    await expect(page.getByTestId(`bot-tray-item-${dismissedItem.id}`)).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect
        .poll(
            async () => {
                const items = await listTray(api, org.id, thread.id, token);
                return items.some((item) => item.id === dismissedItem.id);
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(false);

    const approveRequests: Array<Record<string, unknown>> = [];
    page.on("request", (request) => {
        if (
            request.method() === "POST" &&
            /\/assistant\/threads\/[^/]+\/tray\/approve$/.test(new URL(request.url()).pathname)
        ) {
            try {
                approveRequests.push(request.postDataJSON() as Record<string, unknown>);
            } catch {
                approveRequests.push({});
            }
        }
    });
    await page.getByTestId(`bot-tray-approve-${serverItem.id}`).click();
    await expect
        .poll(
            async () => {
                const items = await listTray(api, org.id, thread.id, token);
                return items.find((item) => item.id === serverItem.id)?.state ?? "";
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe("failed");
    await expect(page.getByTestId(`bot-tray-item-${serverItem.id}`)).toContainText(
        t("assistant.trayFailed"),
    );
    await expect(page.getByTestId(`bot-tray-approve-${serverItem.id}`)).toHaveCount(0);
    expect(approveRequests).toEqual([{ items: [serverItem.id] }]);
});

test("[BOT-06] reauth_required opens the password sheet and retries approval once", async ({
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
    const user = userOf(seed, org);
    const token = await identity.mint(user, { org_id: org.tenant, roles: ["owner"] });
    const thread = await createThread(api, org.id, token);
    const item = await createTrayItem(api, org.id, thread.id, token, {
        kind: "server",
        summary: `Destroy channel state ${suffix}`,
        payload: {},
        risk: "R3",
        destructive: true,
    });
    const auth = await installAuth(page.context(), seed);
    const approveBodies: Array<Record<string, unknown>> = [];
    let approvals = 0;
    await page.route(/\/assistant\/threads\/[^/]+\/tray\/approve(?:\?.*)?$/, async (route) => {
        if (route.request().method() !== "POST") {
            await route.fallback();
            return;
        }
        approvals += 1;
        try {
            approveBodies.push(route.request().postDataJSON() as Record<string, unknown>);
        } catch {
            approveBodies.push({});
        }
        if (approvals === 1) {
            await route.fulfill({
                status: 403,
                contentType: "application/json",
                body: JSON.stringify({
                    code: "reauth_required",
                    message: "reauthenticate before approving a destructive change",
                }),
            });
            return;
        }
        const now = Date.now();
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                thread_id: thread.id,
                applied: 1,
                stale: 0,
                items: [
                    {
                        ...item,
                        state: "applied",
                        applied_at: now,
                        updated_at: now,
                        version: item.version + 1,
                    },
                ],
            }),
        });
    });
    const reauthRequests: Array<Record<string, unknown>> = [];
    page.on("request", (request) => {
        if (
            request.method() === "POST" &&
            /\/v1\/auth\/reauthenticate(?:\?.*)?$/.test(new URL(request.url()).pathname)
        ) {
            try {
                reauthRequests.push(request.postDataJSON() as Record<string, unknown>);
            } catch {
                reauthRequests.push({});
            }
        }
    });

    await openThread(page, openMobile, org.id, thread.id);
    await expect(page.getByTestId("bot-tray")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("bot-tray-toggle").click();
    await expect(page.getByTestId(`bot-tray-item-${item.id}`)).toContainText(
        t("assistant.trayDestructive"),
    );
    await page.getByTestId(`bot-tray-approve-${item.id}`).click();
    await expect(page.getByTestId("bot-reauth-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText(t("assistant.reauthTitle"))).toBeVisible();
    await expect(page.getByTestId("bot-reauth-email-input")).toHaveValue(seed.email);
    await expect(page.getByTestId("bot-reauth-password-input")).toBeVisible();
    await page.waitForTimeout(500);
    await page.screenshot({
        path: testInfo.outputPath(`bot-reauth-${testInfo.project.name}.png`),
    });
    await page.getByTestId("bot-reauth-password-input").fill("e2e-bot-password");
    await page.getByTestId("bot-reauth-confirm").click();
    await expect(page.getByTestId("bot-reauth-sheet")).toHaveCount(0, { timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`bot-tray-item-${item.id}`)).toContainText(
        t("assistant.trayApplied"),
    );
    await expect.poll(() => approvals, { timeout: LOAD_TIMEOUT }).toBe(2);
    expect(approveBodies[0]?.["items"]).toEqual([item.id]);
    expect(approveBodies[0]?.["auth_time"]).toBeUndefined();
    expect(approveBodies[1]?.["items"]).toEqual([item.id]);
    expect(typeof approveBodies[1]?.["auth_time"]).toBe("number");
    expect(auth.calls().filter((call) => call === "POST /v1/auth/reauthenticate")).toHaveLength(1);
    expect(reauthRequests[0]?.["email"]).toBe(seed.email);
    expect(reauthRequests[0]?.["purpose"]).toBe("elevated");
});

test("[BOT-07] asks the bot from a conversation with the conversation context", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const run = readRunJson(e2eOutDir());
    if (run.bridgeUrl === undefined || run.sink === undefined) {
        throw new Error("the e2e run record has no bridge or evolution sink");
    }
    const world = await createReactivityWorld({
        baseUrl: harness.baseUrl,
        globalToken: harness.globalToken,
        api,
        mint: (user, extra) => identity.mint(user, extra),
        bridgeUrl: run.bridgeUrl,
        sinkUrl: run.sink.url,
    });
    const org = world.orgs.x;
    const operator = world.actors.b;
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    await installAuth(page.context(), {
        sub: operator.sub,
        name: operator.name,
        email: operator.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });
    const contact = world.addContact(`BOT Ask ${world.suffix}`);
    await world.inbound("w2", contact, {
        text: `BOT-07 hello ${world.suffix}`,
        id: `bot07-${world.suffix}`,
    });
    let conversationId = "";
    await expect
        .poll(
            async () => {
                try {
                    const found = await world.findConversation(contact, { line: "w2" });
                    conversationId = found?.id ?? "";
                    return conversationId;
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    await openMobile(`/orgs/${org.id}/inbox/${conversationId}`);
    await expect(page.getByTestId("conversation-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-ask-bot")).toHaveCount(0);
    await page.getByTestId("conversation-details-link").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/inbox/${conversationId}/details$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-details-placeholder")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const ask = page.getByTestId("conversation-ask-bot");
    await expect(ask).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(ask).toHaveAttribute("aria-label", `Ask ${t("assistant.headerTitle")}`);

    const messageRequests: Array<Record<string, unknown>> = [];
    page.on("request", (request) => {
        if (
            request.method() === "POST" &&
            /\/assistant\/threads\/[^/]+\/messages$/.test(new URL(request.url()).pathname)
        ) {
            try {
                messageRequests.push(request.postDataJSON() as Record<string, unknown>);
            } catch {
                messageRequests.push({});
            }
        }
    });
    await ask.click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/bot/[^/]+$`));
    const threadId = decodeURIComponent(pathnameOf(page).split("/").filter(Boolean).pop() ?? "");
    expect(threadId).not.toBe("");
    await expect(page.getByTestId("bot-composer-input")).toBeVisible({ timeout: LOAD_TIMEOUT });
    const question = `Summarize this conversation ${world.suffix}`;
    await page.getByTestId("bot-composer-input").fill(question);
    await page.getByTestId("bot-send").click();
    await expect.poll(() => messageRequests.length, { timeout: LOAD_TIMEOUT }).toBeGreaterThanOrEqual(1);
    const context = [
        `@screen inbox.conversation scope="conversation:${conversationId}" (lvl write)`,
        "nav inbox agents knowledge channels team products company help",
    ].join("\n");
    expect(messageRequests[0]?.["text"]).toBe(`${context}\n\n${question}`);
    await expect(page.getByTestId("bot-message-user")).toContainText(question);
    await expect(page.getByTestId("bot-message-user")).not.toContainText("@screen");
    await expect(page.getByTestId("bot-message-assistant")).toContainText("Stub reply:", {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("bot-message-assistant")).toContainText(
        `scope="conversation:${conversationId}"`,
    );
    await page.screenshot({ path: testInfo.outputPath(`bot-ask-${testInfo.project.name}.png`) });
});
