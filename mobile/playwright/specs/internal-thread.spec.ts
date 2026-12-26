import { expect, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import { createReactivityWorld } from "../../../console/playwright/harness/reactivity-seed";
import {
    assetBytes,
    attachFiles,
    bubbleCenter,
    fetchAllInternalMessages,
    touchDrag,
    touchLongPress,
    uploadInternalFileDirect,
} from "../fixtures/reply";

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

test("[RPLFIX-01] internal composer hint fits one line at 320 px in both locales with a long name", async ({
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
    const longTitle = `Atendimento Regional Norte e Sudeste ${world.suffix}`;
    const group = await world.actions.internalCreate("a", ["b", "c"], { title: longTitle });
    await world.actions.internalPost("a", group.id, `RPLFIX-01 hint ${world.suffix}`);
    await applyProjectTheme(page, testInfo.project.name);
    await page.setViewportSize({ width: 320, height: 844 });
    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    const row = page.getByTestId(`internal-conversation-${group.id}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await row.click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/${group.id}$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-title")).toHaveText(longTitle, {
        timeout: LOAD_TIMEOUT,
    });
    await page.evaluate(() => document.fonts?.ready);

    const measureHint = async () => {
        const input = page.getByTestId("internal-composer-input");
        const placeholder = (await input.getAttribute("placeholder")) ?? "";
        const metrics = await input.evaluate((element, text) => {
            const style = getComputedStyle(element);
            const probe = document.createElement("span");
            probe.style.position = "absolute";
            probe.style.left = "-9999px";
            probe.style.top = "0";
            probe.style.visibility = "hidden";
            probe.style.whiteSpace = "pre";
            probe.style.fontFamily = style.fontFamily;
            probe.style.fontSize = style.fontSize;
            probe.style.fontWeight = style.fontWeight;
            probe.style.fontStyle = style.fontStyle;
            probe.style.letterSpacing = style.letterSpacing;
            probe.textContent = text;
            document.body.appendChild(probe);
            const textWidth = probe.getBoundingClientRect().width;
            probe.remove();
            const rect = element.getBoundingClientRect();
            const availableWidth =
                rect.width -
                parseFloat(style.paddingLeft) -
                parseFloat(style.paddingRight) -
                parseFloat(style.borderLeftWidth) -
                parseFloat(style.borderRightWidth);
            return { textWidth, availableWidth };
        }, placeholder);
        const fieldBox = await page.getByTestId("internal-composer-field").boundingBox();
        return { placeholder, ...metrics, fieldHeight: fieldBox?.height ?? 0 };
    };

    const english = await measureHint();
    expect(english.textWidth).toBeLessThanOrEqual(english.availableWidth);
    expect(Math.round(english.fieldHeight)).toBe(44);
    expect(english.placeholder).not.toContain(longTitle);

    await page.evaluate(() => window.localStorage.setItem("poph-console.locale", "pt-BR"));
    await page.reload();
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-title")).toHaveText(longTitle, {
        timeout: LOAD_TIMEOUT,
    });
    await page.evaluate(() => document.fonts?.ready);
    const portuguese = await measureHint();
    expect(portuguese.textWidth).toBeLessThanOrEqual(portuguese.availableWidth);
    expect(Math.round(portuguese.fieldHeight)).toBe(44);
    expect(portuguese.placeholder).not.toBe(english.placeholder);
    expect(portuguese.placeholder).not.toContain(longTitle);
    await testInfo.attach("placeholder-measurements.json", {
        body: JSON.stringify({ "en-US": english, "pt-BR": portuguese }, null, 2),
        contentType: "application/json",
    });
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

interface InternalMessageJson extends Record<string, unknown> {
    id: string;
    text?: string | null;
    author_id?: string | null;
    author_name?: string | null;
    attachments?: Array<{ name?: string | null }> | null;
    reply?: {
        message_id?: string | null;
        state?: string;
        kind?: string;
        text?: string | null;
    } | null;
}

async function allInternalMessages(
    harness: { baseUrl: string },
    token: string,
    orgId: string,
    conversationId: string,
): Promise<InternalMessageJson[]> {
    return (await fetchAllInternalMessages(
        harness.baseUrl,
        token,
        orgId,
        conversationId,
    )) as unknown as InternalMessageJson[];
}

async function waitForInternalMessageMatch(
    harness: { baseUrl: string },
    token: string,
    orgId: string,
    conversationId: string,
    predicate: (item: InternalMessageJson) => boolean,
): Promise<InternalMessageJson> {
    let found: InternalMessageJson | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const items = await allInternalMessages(
                        harness,
                        token,
                        orgId,
                        conversationId,
                    );
                    found = items.find(predicate);
                    return found !== undefined;
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return found as InternalMessageJson;
}

test("[INT-03] internal direct thread loads message 201 and quotes with media in both directions", async ({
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
    await applyProjectTheme(page, testInfo.project.name);

    const direct = await world.actions.internalCreate("a", ["b"]);
    let lastMessage: Record<string, unknown> = {};
    const lastText = `INT-03 message 201 ${world.suffix}`;
    for (let index = 1; index <= 201; index += 1) {
        const text = index === 201 ? lastText : `INT-03 history ${index} ${world.suffix}`;
        const message = await world.actions.internalPost("a", direct.id, text);
        if (index === 201) {
            lastMessage = message as unknown as Record<string, unknown>;
        }
    }
    const lastId = String(lastMessage["id"] ?? "");
    expect(lastId).not.toBe("");

    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    const row = page.getByTestId(`internal-conversation-${direct.id}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await row.click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/${direct.id}$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(lastText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const allMessages = await allInternalMessages(
        harness,
        viewer.token,
        org.id,
        direct.id,
    );
    expect(allMessages.length).toBe(201);

    const incomingCaption = `INT-03 photo reply ${world.suffix}`;
    await uploadInternalFileDirect({
        baseUrl: harness.baseUrl,
        token: sender.token,
        orgId: org.id,
        conversationId: direct.id,
        bytes: assetBytes("tiny.jpg"),
        name: "int03-photo.jpg",
        mime: "image/jpeg",
        caption: incomingCaption,
        replyToMessageId: lastId,
    });
    await expect(page.getByText(incomingCaption)).toBeVisible({ timeout: LOAD_TIMEOUT });
    const incoming = await waitForInternalMessageMatch(
        harness,
        viewer.token,
        org.id,
        direct.id,
        (item) =>
            item.text === incomingCaption &&
            (item.attachments ?? []).some((attachment) => attachment.name === "int03-photo.jpg"),
    );
    expect(incoming.reply).toMatchObject({
        message_id: lastId,
        state: "linked",
        kind: "text",
        text: lastText,
    });
    const incomingQuote = page.getByTestId(`internal-message-quote-${incoming.id}`);
    await expect(incomingQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-message-quote-${incoming.id}-name`),
    ).toHaveText(sender.name);
    await expect(
        page.getByTestId(`internal-message-quote-${incoming.id}-line`),
    ).toContainText(lastText);

    const { point } = await bubbleCenter(page, `internal-message-${lastId}`);
    await touchDrag(page, point, { x: Math.min(point.x + 120, 382), y: point.y });
    await expect(page.getByTestId("internal-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(
        page.getByTestId("internal-composer-reply-banner-quote-line"),
    ).toContainText(lastText);
    await expect(
        page.getByTestId("internal-composer-reply-banner-quote-name"),
    ).toHaveText(sender.name);
    const outgoingCaption = `INT-03 outgoing file ${world.suffix}`;
    await attachFiles(page, "internal-composer-attach", [
        { name: "int03-outgoing.pdf", mimeType: "application/pdf", buffer: assetBytes("tiny.pdf") },
    ]);
    await expect(page.getByText("int03-outgoing.pdf").first()).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-composer-input").fill(outgoingCaption);
    await page.getByTestId("internal-send").click();
    await expect(page.getByText(outgoingCaption)).toBeVisible({ timeout: LOAD_TIMEOUT });
    const outgoing = await waitForInternalMessageMatch(
        harness,
        viewer.token,
        org.id,
        direct.id,
        (item) =>
            (item.attachments ?? []).some(
                (attachment) => attachment.name === "int03-outgoing.pdf",
            ) && item.reply !== null && item.reply !== undefined,
    );
    expect(outgoing.reply).toMatchObject({
        message_id: lastId,
        state: "linked",
        kind: "text",
        text: lastText,
    });
    expect(outgoing.author_id).toBe(viewer.actorId);
    const outgoingQuote = page.getByTestId(`internal-message-quote-${outgoing.id}`);
    await expect(outgoingQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-message-quote-${outgoing.id}-line`),
    ).toContainText(lastText);
    await outgoingQuote.tap();
    await expect(page.getByTestId(`internal-message-highlight-${lastId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.screenshot({
        path: testInfo.outputPath(`internal-03-201-media-${testInfo.project.name}.png`),
    });
});

test("[INT-04] internal group thread replies with a quote, receives media with quote and keeps drafts per conversation", async ({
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
    await applyProjectTheme(page, testInfo.project.name);

    const groupTitle = `INT-04 Group ${world.suffix}`;
    const group = await world.actions.internalCreate("a", ["b", "c"], { title: groupTitle });
    const originalText = `INT-04 group original ${world.suffix}`;
    const original = await world.actions.internalPost("a", group.id, originalText);
    const direct = await world.actions.internalCreate("a", ["b"]);
    await world.actions.internalPost("a", direct.id, `INT-04 direct ${world.suffix}`);

    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    const groupRow = page.getByTestId(`internal-conversation-${group.id}`);
    const directRow = page.getByTestId(`internal-conversation-${direct.id}`);
    await expect(groupRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(directRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await groupRow.click();
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const { point } = await bubbleCenter(page, `internal-message-${original.id}`);
    await touchLongPress(page, point, 560);
    await expect(page.getByTestId("message-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("message-sheet-reply").click();
    await expect(page.getByTestId("internal-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(
        page.getByTestId("internal-composer-reply-banner-quote-name"),
    ).toHaveText(sender.name);
    await expect(
        page.getByTestId("internal-composer-reply-banner-quote-line"),
    ).toContainText(originalText);
    const draftText = `INT-04 group reply ${world.suffix}`;
    await page.getByTestId("internal-composer-input").fill(draftText);
    await page.getByTestId("internal-thread-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(directRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await directRow.click();
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-composer-input")).toHaveValue("");
    await expect(page.getByTestId("internal-composer-reply-banner")).toHaveCount(0);
    await page.getByTestId("internal-thread-back").click();
    await expect(groupRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await groupRow.click();
    await expect(page.getByTestId("internal-composer-input")).toHaveValue(draftText);
    await expect(page.getByTestId("internal-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(
        page.getByTestId("internal-composer-reply-banner-quote-line"),
    ).toContainText(originalText);
    await page.getByTestId("internal-send").click();
    await expect(page.getByText(draftText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-composer-reply-banner")).toHaveCount(0);
    const sent = await waitForInternalMessageMatch(
        harness,
        viewer.token,
        org.id,
        group.id,
        (item) => item.text === draftText && item.author_id === viewer.actorId,
    );
    expect(sent.reply).toMatchObject({
        message_id: original.id,
        state: "linked",
        kind: "text",
        text: originalText,
    });
    const sentQuote = page.getByTestId(`internal-message-quote-${sent.id}`);
    await expect(sentQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-message-quote-${sent.id}-name`),
    ).toHaveText(sender.name);

    const incomingCaption = `INT-04 group photo ${world.suffix}`;
    await uploadInternalFileDirect({
        baseUrl: harness.baseUrl,
        token: sender.token,
        orgId: org.id,
        conversationId: group.id,
        bytes: assetBytes("tiny.jpg"),
        name: "int04-photo.jpg",
        mime: "image/jpeg",
        caption: incomingCaption,
        replyToMessageId: sent.id,
    });
    await expect(page.getByText(incomingCaption)).toBeVisible({ timeout: LOAD_TIMEOUT });
    const incoming = await waitForInternalMessageMatch(
        harness,
        viewer.token,
        org.id,
        group.id,
        (item) =>
            item.text === incomingCaption &&
            (item.attachments ?? []).some((attachment) => attachment.name === "int04-photo.jpg"),
    );
    expect(incoming.reply).toMatchObject({
        message_id: sent.id,
        state: "linked",
        kind: "text",
        text: draftText,
    });
    const incomingQuote = page.getByTestId(`internal-message-quote-${incoming.id}`);
    await expect(incomingQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-message-quote-${incoming.id}-name`),
    ).toHaveText(t("conversation.reply.you"));
    await expect(
        page.getByTestId(`internal-message-quote-${incoming.id}-line`),
    ).toContainText(draftText);
    await incomingQuote.tap();
    await expect(page.getByTestId(`internal-message-highlight-${sent.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.screenshot({
        path: testInfo.outputPath(`internal-04-group-media-${testInfo.project.name}.png`),
    });
});
