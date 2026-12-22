import { expect, test, uniquePart } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { createReactivityWorld } from "../../../console/playwright/harness/reactivity-seed";
import { createOrg } from "../../../console/playwright/harness/seed";
import { t, tPt } from "../../../console/playwright/fixtures/i18n";

const LOAD_TIMEOUT = 30_000;
const BADGE_TIMEOUT = 20_000;

async function shellGeometry(page: import("@playwright/test").Page) {
    return page.evaluate(() => {
        const top = document.querySelector<HTMLElement>('[data-testid="org-shell-top"]');
        const header = document.querySelector<HTMLElement>('[data-testid="org-header"]');
        const tabbar = document.querySelector<HTMLElement>('[data-testid="shell-tabbar"]');
        const connectionBar = document.querySelector<HTMLElement>(
            '[data-testid="connection-bar-frame"]',
        );
        if (top === null || header === null || tabbar === null) return null;
        const headerStyle = window.getComputedStyle(header);
        const tabbarStyle = window.getComputedStyle(tabbar);
        return {
            shellTopPaddingTop: window.getComputedStyle(top).paddingTop,
            connectionBarHeight:
                connectionBar === null ? 0 : connectionBar.getBoundingClientRect().height,
            headerPaddingTop: headerStyle.paddingTop,
            headerPaddingLeft: headerStyle.paddingLeft,
            headerPaddingRight: headerStyle.paddingRight,
            headerTop: header.getBoundingClientRect().top,
            tabbarPaddingBottom: tabbarStyle.paddingBottom,
            tabbarPaddingLeft: tabbarStyle.paddingLeft,
            tabbarPaddingRight: tabbarStyle.paddingRight,
            tabbarBottom: tabbar.getBoundingClientRect().bottom,
            viewportHeight: window.innerHeight,
        };
    });
}

test("[SHL-01] tabs carry live unread badges from one org events stream", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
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
    await installAuth(page.context(), {
        sub: operator.sub,
        name: operator.name,
        email: operator.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });

    const streamUrls: string[] = [];
    const pageErrors: string[] = [];
    page.on("request", (request) => {
        const url = request.url();
        if (url.includes(`/admin/v1/orgs/${org.id}/events`)) streamUrls.push(url);
    });
    page.on("pageerror", (error) => {
        pageErrors.push(error.message);
    });

    await openMobile("/");
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    const geometry = await shellGeometry(page);
    expect(geometry).not.toBeNull();
    expect(geometry?.shellTopPaddingTop).toBe("0px");
    expect(geometry?.connectionBarHeight).toBe(0);
    await expect(page.getByTestId("inbox-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("connection-bar")).toHaveCount(0);
    expect(geometry?.headerPaddingTop).toBe("8px");
    expect(geometry?.headerPaddingLeft).toBe("12px");
    expect(geometry?.headerPaddingRight).toBe("12px");
    expect(geometry?.headerTop).toBe(0);
    expect(geometry?.tabbarPaddingBottom).toBe("0px");
    expect(geometry?.tabbarPaddingLeft).toBe("0px");
    expect(geometry?.tabbarPaddingRight).toBe("0px");
    expect(geometry?.tabbarBottom).toBe(geometry?.viewportHeight);
    await expect(page.getByTestId("tab-inbox")).toHaveAttribute("aria-selected", "true");
    await expect(page.getByTestId("tab-inbox-badge")).toHaveCount(0);
    await expect(page.getByTestId("tab-internal-badge")).toHaveCount(0);
    await expect.poll(async () => streamUrls.length, { timeout: 15_000 }).toBe(1);
    expect(streamUrls[0]).toContain(`/admin/v1/orgs/${org.id}/events`);

    const contactOne = world.contact("c1");
    const firstText = `SHL-01 queue ${world.suffix}`;
    await world.inbound("w2", contactOne, { text: firstText });
    await expect(page.getByTestId("tab-inbox-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });

    const contactTwo = world.contact("c2");
    await world.inbound("w2", contactTwo, { text: `SHL-01 queue two ${world.suffix}` });
    await expect(page.getByTestId("tab-inbox-badge")).toHaveText("2", {
        timeout: BADGE_TIMEOUT,
    });

    let firstConversationId = "";
    await expect
        .poll(
            async () => {
                const found = await world.findConversation(contactOne, { line: "w2" });
                firstConversationId = found?.id ?? "";
                return firstConversationId;
            },
            { timeout: BADGE_TIMEOUT },
        )
        .not.toBe("");
    let firstMessageId = "";
    await expect
        .poll(
            async () => {
                try {
                    const items = await world.actions.messages("m", firstConversationId);
                    firstMessageId = items[items.length - 1]?.id ?? "";
                    return firstMessageId;
                } catch {
                    return "";
                }
            },
            { timeout: BADGE_TIMEOUT },
        )
        .not.toBe("");
    await world.actions.read("b", firstConversationId, firstMessageId);
    await expect(page.getByTestId("tab-inbox-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });

    const internal = await world.actions.internalCreate("a", ["b"]);
    const posted = await world.actions.internalPost(
        "a",
        internal.id,
        `SHL-01 internal ${world.suffix}`,
    );
    await expect(page.getByTestId("tab-internal-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });
    await world.actions.internalRead("b", internal.id, posted.id);
    await expect(page.getByTestId("tab-internal-badge")).toHaveCount(0, {
        timeout: BADGE_TIMEOUT,
    });

    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal`));
    await expect(page.getByTestId("internal-placeholder")).toBeVisible();
    await expect(page.getByTestId("internal-feed-banner")).toHaveCount(0);
    await page.getByTestId("tab-bot").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/bot`));
    await expect(page.getByTestId("bot-placeholder")).toBeVisible();
    await page.getByTestId("tab-account").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/account`));
    await expect(page.getByTestId("account-screen")).toBeVisible();
    await page.getByTestId("tab-inbox").click();
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible();

    await page.waitForTimeout(500);
    expect(streamUrls).toHaveLength(1);
    expect(pageErrors).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath("shell-tabs-dark.png") });
});

test("[SHL-02] account switches theme and language and persists across reload", async ({
    page,
    org,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await installAuth(page.context(), {
        sub: "usr_e2e_mobile_shell",
        name: "E2E Shell Operator",
        email: "shell@e2e.invalid",
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["owner"] }],
    });
    const shellToken = await identity.mint(
        {
            sub: "usr_e2e_mobile_shell",
            name: "E2E Shell Operator",
            email: "shell@e2e.invalid",
            roles: ["owner"],
            tenant: org.tenant,
        },
        { org_id: org.tenant, roles: ["owner"] },
    );
    const eventsRequest = page.waitForRequest(
        (request) => request.url().includes(`/admin/v1/orgs/${org.id}/events`),
        { timeout: LOAD_TIMEOUT },
    );
    await openMobile("/");
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await eventsRequest;
    await api.request(
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(org.id)}/internal-conversations`,
        shellToken,
        { participant_ids: ["user:usr_e2e_mobile_shell_peer"] },
    );
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe("dark");
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: 15_000,
    });
    await page.screenshot({ path: testInfo.outputPath("shell-tabs-dark.png") });

    await page.getByTestId("org-switcher-button").click();
    await expect(page.getByTestId("org-switcher-sheet")).toBeVisible();
    await expect(page.getByTestId(`org-option-${org.tenant}`)).toBeVisible();
    await page.waitForTimeout(400);
    await page.screenshot({ path: testInfo.outputPath("shell-org-switcher-dark.png") });
    await page.getByTestId("org-switcher-sheet-close").click();
    await expect(page.getByTestId("org-switcher-sheet")).toHaveCount(0);

    await page.getByTestId("tab-account").click();
    await expect(page.getByTestId("account-screen")).toBeVisible();
    await expect(page.getByText("E2E Shell Operator", { exact: true })).toBeVisible();
    await expect(page.getByText("shell@e2e.invalid", { exact: true })).toBeVisible();
    await expect(page.getByTestId("account-org-row")).toContainText(org.name);
    await page.screenshot({ path: testInfo.outputPath("shell-account-dark.png") });

    await page.getByTestId("tab-en-US").click();
    await expect(page.getByTestId("tab-account")).toContainText(t("shell.accountName"));
    await page.getByTestId("tab-pt-BR").click();
    await expect(page.getByTestId("tab-account")).toContainText(tPt("shell.accountName"));
    await expect(page.getByTestId("tab-inbox")).toContainText(tPt("shell.navInbox"));
    await expect(page.getByTestId("tab-internal")).toContainText(tPt("inbox.scopeInternal"));
    await expect(page.getByTestId("tab-bot")).toContainText(tPt("assistant.headerTitle"));
    await expect(page.getByTestId("account-screen")).toContainText(
        tPt("common.languageSwitcherLabel"),
    );
    expect(await page.evaluate(() => window.localStorage.getItem("poph-console.locale"))).toBe(
        "pt-BR",
    );

    await page.getByTestId("tab-light").click();
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe("light");
    await expect
        .poll(() => page.evaluate(() => document.documentElement.style.colorScheme), {
            timeout: 15_000,
        })
        .toBe("light");
    expect(await page.evaluate(() => window.localStorage.getItem("poph-console.theme"))).toBe(
        "light",
    );
    await page.screenshot({ path: testInfo.outputPath("shell-account-light.png") });

    await page.getByTestId("account-org-row").click();
    await expect(page.getByTestId("org-switcher-sheet")).toBeVisible();
    await page.waitForTimeout(400);
    await page.screenshot({ path: testInfo.outputPath("shell-org-switcher-light.png") });
    await page.getByTestId("org-switcher-sheet-close").click();
    await expect(page.getByTestId("org-switcher-sheet")).toHaveCount(0);

    const reloadEventsRequest = page.waitForRequest(
        (request) => request.url().includes(`/admin/v1/orgs/${org.id}/events`),
        { timeout: LOAD_TIMEOUT },
    );
    await page.reload();
    await expect(page.getByTestId("account-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe("light");
    await expect(page.getByTestId("tab-account")).toContainText(tPt("shell.accountName"), {
        timeout: 15_000,
    });
    await expect(page.getByTestId("account-screen")).toContainText(
        tPt("common.languageSwitcherLabel"),
    );
    expect(await page.evaluate(() => window.localStorage.getItem("poph-console.theme"))).toBe(
        "light",
    );
    expect(await page.evaluate(() => window.localStorage.getItem("poph-console.locale"))).toBe(
        "pt-BR",
    );
    await reloadEventsRequest;
    await api.request(
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(org.id)}/internal-conversations`,
        shellToken,
        { participant_ids: ["user:usr_e2e_mobile_shell_peer_2"] },
    );
    await expect(page.getByTestId("org-events-status-label")).toHaveText(tPt("inbox.live"), {
        timeout: 15_000,
    });

    await page.getByTestId("tab-inbox").click();
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath("shell-tabs-light.png") });
});

test("[SHL-02] account switches organization from the org switcher sheet", async ({
    page,
    harness,
    org,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    const suffix = uniquePart();
    const secondName = `Shell Second ${suffix}`;
    const secondTenant = `e2e-shell-second-${suffix}`;
    const created = await createOrg(api, harness.globalToken, {
        name: secondName,
        slug: `e2e-shell-second-${suffix}`,
        externalTenantId: secondTenant,
    });
    await installAuth(page.context(), {
        sub: "usr_e2e_mobile_multi",
        name: "E2E Shell Multi",
        email: "multi@e2e.invalid",
        organizations: [
            { org_id: org.tenant, name: org.name, roles: ["owner"] },
            { org_id: secondTenant, name: secondName, roles: ["owner"] },
        ],
    });
    const multiToken = await identity.mint(
        {
            sub: "usr_e2e_mobile_multi",
            name: "E2E Shell Multi",
            email: "multi@e2e.invalid",
            roles: ["owner"],
            tenant: org.tenant,
        },
        { org_id: org.tenant, roles: ["owner"] },
    );
    const eventsRequest = page.waitForRequest(
        (request) => request.url().includes(`/admin/v1/orgs/${org.id}/events`),
        { timeout: LOAD_TIMEOUT },
    );
    await openMobile("/");
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await eventsRequest;
    await api.request(
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(org.id)}/internal-conversations`,
        multiToken,
        { participant_ids: ["user:usr_e2e_mobile_multi_peer"] },
    );
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: 15_000,
    });

    await page.getByTestId("tab-account").click();
    await expect(page.getByTestId("account-screen")).toBeVisible();
    await page.getByTestId("account-org-row").click();
    await expect(page.getByTestId("org-switcher-sheet")).toBeVisible();
    await expect(page.getByTestId(`org-option-${org.tenant}`)).toBeVisible();
    await expect(page.getByTestId(`org-option-${secondTenant}`)).toBeVisible();
    await page.waitForTimeout(400);
    await page.screenshot({ path: testInfo.outputPath("shell-org-switcher-multi.png") });

    await page.getByTestId(`org-option-${secondTenant}`).click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${created.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("org-header-name")).toHaveText(secondName);
    expect(
        await page.evaluate(() => window.sessionStorage.getItem("poph-console.activeTenant")),
    ).toBe(secondTenant);
});
