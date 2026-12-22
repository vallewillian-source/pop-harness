import { expect, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import { createReactivityWorld } from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;
const BADGE_TIMEOUT = 20_000;

async function applyProjectTheme(
    page: import("@playwright/test").Page,
    projectName: string,
): Promise<void> {
    if (projectName !== "mobile-light") return;
    await page.addInitScript(() => {
        window.localStorage.setItem("poph-console.theme", "light");
    });
}

test("[INT-01] internal list shows unread badges, previews and search", async ({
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
    const viewer = world.actors.b;
    const sender = world.actors.a;
    await installAuth(page.context(), {
        sub: viewer.sub,
        name: viewer.name,
        email: viewer.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });

    const directText = `INT-01 direct ${world.suffix}`;
    const direct = await world.actions.internalCreate("a", ["b"]);
    await world.actions.internalPost("a", direct.id, directText);

    const groupTitle = `INT-01 Group ${world.suffix}`;
    const groupText = `INT-01 group ${world.suffix}`;
    const group = await world.actions.internalCreate("a", ["b", "c"], { title: groupTitle });
    await world.actions.internalPost("a", group.id, groupText);

    await applyProjectTheme(page, testInfo.project.name);
    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-list-title")).toHaveText(t("internal.pageTitle"));
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: BADGE_TIMEOUT,
    });

    const directRow = page.getByTestId(`internal-conversation-${direct.id}`);
    const groupRow = page.getByTestId(`internal-conversation-${group.id}`);
    await expect(directRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(groupRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(directRow).toContainText(sender.name);
    await expect(directRow).toContainText(directText);
    await expect(page.getByTestId(`internal-conversation-unread-${direct.id}`)).toHaveText("1");
    await expect(groupRow).toContainText(groupTitle);
    await expect(groupRow).toContainText(`${sender.name}: ${groupText}`);
    await expect(page.getByTestId(`internal-conversation-unread-${group.id}`)).toHaveText("1");
    await page.screenshot({ path: testInfo.outputPath(`internal-list-${testInfo.project.name}.png`) });

    await page.getByTestId("internal-search-input").fill("Group");
    await expect(groupRow).toBeVisible();
    await expect(directRow).toHaveCount(0);

    await page.getByTestId("internal-search-input").fill(`missing-${world.suffix}`);
    await expect(page.getByTestId("internal-filtered-empty")).toBeVisible();
    await expect(page.getByTestId("internal-clear-filters")).toBeVisible();
    await page.getByTestId("internal-clear-filters").click();
    await expect(directRow).toBeVisible();
    await expect(groupRow).toBeVisible();
    await expect(page.getByTestId("internal-search-input")).toHaveValue("");
});

test("[INT-02] opens the thread, marks read, sends and receives a live message", async ({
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
    const viewer = world.actors.b;
    const sender = world.actors.a;
    await installAuth(page.context(), {
        sub: viewer.sub,
        name: viewer.name,
        email: viewer.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });

    const created = await world.actions.internalCreate("a", ["b"]);
    const conversationId = created.id;
    const historyText = `INT-02 history ${world.suffix}`;
    await world.actions.internalPost("a", conversationId, historyText);

    await applyProjectTheme(page, testInfo.project.name);
    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("tab-internal-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    const row = page.getByTestId(`internal-conversation-${conversationId}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-conversation-unread-${conversationId}`),
    ).toHaveText("1");
    await row.click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/${conversationId}$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-header")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("tab-internal")).toHaveCount(0);
    const headerBox = await page.getByTestId("internal-thread-header").boundingBox();
    expect(headerBox?.height ?? 999).toBeLessThanOrEqual(56);
    await expect(page.getByTestId("internal-thread-title")).toHaveText(sender.name, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-summary")).toContainText(
        "2 participants",
    );
    const composerBox = await page.getByTestId("internal-composer").boundingBox();
    expect(composerBox?.height ?? 999).toBeLessThanOrEqual(56);
    await expect(page.getByText(historyText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("internal-thread-mark-read")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-thread-mark-read").click();
    await expect(page.getByTestId("internal-thread-mark-read")).toHaveCount(0);

    await expect
        .poll(
            async () => {
                const items = await world.actions.internalList("b");
                const found = items.find((item) => item.id === conversationId);
                return typeof found?.unread === "number" ? found.unread : -1;
            },
            { timeout: 15_000 },
        )
        .toBe(0);
    await expect(page.getByTestId("tab-internal-badge")).toHaveCount(0, {
        timeout: BADGE_TIMEOUT,
    });

    const replyText = `INT-02 reply ${world.suffix}`;
    await expect(page.getByTestId("internal-thread-mark-read")).toHaveCount(0);
    await page.getByTestId("internal-composer-input").fill(replyText);
    await page.getByTestId("internal-send").click();
    await expect(page.getByText(replyText)).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(
            async () => {
                const items = await world.actions.internalMessages("b", conversationId);
                return items.some(
                    (item) => item.text === replyText && item.author_id === viewer.actorId,
                );
            },
            { timeout: 15_000 },
        )
        .toBe(true);

    const liveText = `INT-02 live ${world.suffix}`;
    await world.actions.internalPost("a", conversationId, liveText);
    await expect(page.getByText(liveText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.screenshot({
        path: testInfo.outputPath(`internal-thread-${testInfo.project.name}.png`),
    });

    await page.getByTestId("internal-thread-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(row).toContainText(liveText);
    await expect(
        page.getByTestId(`internal-conversation-unread-${conversationId}`),
    ).toHaveCount(0);
});
