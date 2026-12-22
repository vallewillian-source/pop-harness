import { deflateSync } from "node:zlib";
import type { Page } from "@playwright/test";
import { expect, test } from "../fixtures/app";
import { installAuthRoutes } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t, tPt } from "../../../console/playwright/fixtures/i18n";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type MessageRecord,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";
import { shell as shellEn } from "../../src/i18n/en-US/shell";

const LOAD_TIMEOUT = 30_000;

function crc32(bytes: Uint8Array): number {
    let crc = 0xffffffff;
    for (const byte of bytes) {
        crc ^= byte;
        for (let bit = 0; bit < 8; bit += 1) {
            crc = (crc & 1) === 1 ? 0xedb88320 ^ (crc >>> 1) : crc >>> 1;
        }
    }
    return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Buffer): Buffer {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length, 0);
    const typeBytes = Buffer.from(type, "ascii");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([typeBytes, data])), 0);
    return Buffer.concat([length, typeBytes, data, crc]);
}

function samplePng(width = 400, height = 300): Buffer {
    const raw = Buffer.alloc((width * 3 + 1) * height);
    for (let y = 0; y < height; y += 1) {
        const row = y * (width * 3 + 1);
        raw[row] = 0;
        for (let x = 0; x < width; x += 1) {
            const offset = row + 1 + x * 3;
            raw[offset] = 245;
            raw[offset + 1] = 166;
            raw[offset + 2] = y % 2 === 0 ? 35 : 36;
        }
    }
    const header = Buffer.alloc(13);
    header.writeUInt32BE(width, 0);
    header.writeUInt32BE(height, 4);
    header[8] = 8;
    header[9] = 2;
    header[10] = 0;
    header[11] = 0;
    header[12] = 0;
    return Buffer.concat([
        Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        pngChunk("IHDR", header),
        pngChunk("IDAT", deflateSync(raw)),
        pngChunk("IEND", Buffer.alloc(0)),
    ]);
}

const PNG_BYTES = samplePng();

interface AttachmentJson {
    id: string;
    name: string | null;
    mime: string | null;
}

interface WorldSetup {
    world: ReactivityWorld;
    org: { id: string; name: string; tenant: string };
    operator: ReactivityActorData;
    theme: "dark" | "light";
}

async function setupWorld(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
    projectName: string,
): Promise<WorldSetup> {
    const run = readRunJson(e2eOutDir());
    if (typeof run.bridgeUrl !== "string" || run.sink === undefined) {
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
    const theme = projectName === "mobile-light" ? "light" : "dark";
    await page.context().addInitScript((value) => {
        window.localStorage.setItem("poph-console.theme", value);
    }, theme);
    await installAuthRoutes(
        page.context(),
        {
            sub: operator.sub,
            name: operator.name,
            email: operator.email,
            organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
        },
        run.bridgeUrl,
    );
    return { world, org, operator, theme };
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: "w1" | "w2" | "w3" = "w2",
): Promise<ConversationRecord> {
    let found: ConversationRecord | null = null;
    await expect
        .poll(
            async () => {
                try {
                    found = await world.findConversation(contact, { line });
                    return found?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    if (found === null) throw new Error("conversation was not created");
    return found;
}

function attachmentsOf(message: MessageRecord): AttachmentJson[] {
    const raw = message["attachments"];
    if (!Array.isArray(raw)) return [];
    return raw.filter(
        (entry): entry is AttachmentJson =>
            typeof entry === "object" &&
            entry !== null &&
            typeof (entry as { id?: unknown }).id === "string",
    );
}

async function openConversation(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    conversationId: string,
): Promise<void> {
    await openMobile(
        `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-header-name")).toBeVisible();
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

async function boxOf(page: Page, testId: string): Promise<{
    x: number;
    y: number;
    width: number;
    height: number;
}> {
    const locator = page.getByTestId(testId);
    await locator.scrollIntoViewIfNeeded();
    const box = await locator.boundingBox();
    if (box === null) throw new Error(`element has no box: ${testId}`);
    return box;
}

async function frameHeight(page: Page): Promise<number> {
    return page.getByTestId("connection-bar-frame").evaluate((element) => {
        return element.getBoundingClientRect().height;
    });
}

test("[RCM-01] one connection bar above the header appears after 1.2s, stays at least 800ms, offers Try now, fails with Reconnect and recovers", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { org, theme } = await setupWorld(page, harness, api, identity, testInfo.project.name);
    let mode: "abort" | "fail" | "open" = "abort";
    await page.route(/\/admin\/v1\/orgs\/[^/]+\/events(?:\?.*)?$/, async (route) => {
        if (mode === "abort") {
            await route.abort();
            return;
        }
        if (mode === "fail") {
            await route.fulfill({
                status: 403,
                contentType: "application/json",
                body: JSON.stringify({ code: "forbidden", message: "forbidden" }),
            });
            return;
        }
        await route.fallback();
    });
    let firstFailureAt = 0;
    page.on("requestfailed", (request) => {
        if (firstFailureAt === 0 && new URL(request.url()).pathname.endsWith("/events")) {
            firstFailureAt = Date.now();
        }
    });

    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expectTheme(page, theme);
    await expect(page.getByTestId("org-header")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("org-events-status-label")).toHaveCount(0);

    let firstSeenAt = 0;
    await expect
        .poll(
            async () => {
                const height = await frameHeight(page);
                if (height > 0 && firstSeenAt === 0) firstSeenAt = Date.now();
                return height;
            },
            { timeout: 15_000, intervals: [50] },
        )
        .toBeGreaterThanOrEqual(31);
    expect(firstFailureAt).toBeGreaterThan(0);
    expect(firstSeenAt - firstFailureAt).toBeGreaterThanOrEqual(1000);
    const label = await page.getByTestId("connection-bar-label").innerText();
    expect([shellEn["connecting"], shellEn["reconnecting"]]).toContain(label.trim());
    const frameBox = await boxOf(page, "connection-bar-frame");
    const headerBox = await boxOf(page, "org-header");
    expect(frameBox.y).toBeLessThan(headerBox.y);
    expect(frameBox.height).toBeLessThanOrEqual(33);
    await expect(page.getByTestId("org-events-status-label")).toHaveCount(0);
    await expect(page.getByTestId("inbox-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("internal-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("conversation-feed-banner")).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-01-connection-bar-${testInfo.project.name}.png`),
    });

    mode = "open";
    await expect
        .poll(() => frameHeight(page), { timeout: 30_000, intervals: [100] })
        .toBe(0);
    const hiddenAt = Date.now();
    expect(hiddenAt - firstSeenAt).toBeGreaterThanOrEqual(750);
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: LOAD_TIMEOUT,
    });

    mode = "abort";
    await openMobile(`/orgs/${org.id}/inbox`);
    await expect(page.getByTestId("connection-bar-action")).toHaveText(shellEn["tryNow"], {
        timeout: 25_000,
    });
    await expect
        .poll(() => frameHeight(page), { timeout: 10_000 })
        .toBeGreaterThanOrEqual(43);
    await expect(page.getByTestId("org-events-status-label")).toHaveCount(0);

    mode = "fail";
    await page.getByTestId("connection-bar").click();
    await expect(page.getByTestId("connection-bar-label")).toHaveText(shellEn["noConnection"], {
        timeout: 30_000,
    });
    await expect(page.getByTestId("connection-bar-alert")).toBeVisible();
    await expect(page.getByTestId("connection-bar-action")).toHaveText(shellEn["reconnect"]);
    await expect
        .poll(() => frameHeight(page), { timeout: 10_000 })
        .toBeGreaterThanOrEqual(43);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-01-connection-failed-${testInfo.project.name}.png`),
    });

    mode = "open";
    await page.getByTestId("connection-bar").click();
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: 30_000,
    });
    await expect.poll(() => frameHeight(page), { timeout: 15_000 }).toBe(0);
    await expect(page.getByTestId("connection-bar")).toHaveCount(0);
});

test("[RCM-02] search sits above the filters without a visible label and keeps its accessible name, in en-US and pt-BR", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { org } = await setupWorld(page, harness, api, identity, testInfo.project.name);

    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("inbox-search-input")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-search-input")).toHaveAttribute(
        "aria-label",
        t("inbox.searchLabel"),
    );
    await expect(page.getByText(t("inbox.searchLabel"), { exact: true })).toHaveCount(0);
    const inboxSearch = await boxOf(page, "inbox-search");
    const departmentButton = await boxOf(page, "inbox-department-button");
    expect(inboxSearch.y).toBeLessThan(departmentButton.y);
    const titleBox = await boxOf(page, "inbox-title");
    expect(titleBox.y).toBeLessThan(inboxSearch.y);

    await page.getByTestId("tab-internal").click();
    await expect(page.getByTestId("internal-search-input")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-search-input")).toHaveAttribute(
        "aria-label",
        t("internal.searchLabel"),
    );
    await expect(page.getByText(t("internal.searchLabel"), { exact: true })).toHaveCount(0);
    const internalSearch = await boxOf(page, "internal-search");
    const tabs = await boxOf(page, "internal-list-tabs");
    expect(internalSearch.y).toBeLessThan(tabs.y);

    await openMobile(`/orgs/${org.id}/internal/new`);
    await expect(page.getByTestId("internal-new-search-input")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-new-search-input")).toHaveAttribute(
        "aria-label",
        t("internal.searchLabel"),
    );
    await expect(page.getByText(t("internal.searchLabel"), { exact: true })).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-02-search-${testInfo.project.name}.png`),
    });

    await page.evaluate(() => {
        window.localStorage.setItem("poph-console.locale", "pt-BR");
    });
    await openMobile(`/orgs/${org.id}/inbox`);
    await expect(page.getByTestId("inbox-search-input")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-search-input")).toHaveAttribute(
        "aria-label",
        tPt("inbox.searchLabel"),
    );
    await expect(page.getByText(tPt("inbox.searchLabel"), { exact: true })).toHaveCount(0);
    const ptSearch = await boxOf(page, "inbox-search");
    const ptDepartmentButton = await boxOf(page, "inbox-department-button");
    expect(ptSearch.y).toBeLessThan(ptDepartmentButton.y);
});

test("[RCM-03] resting measures hold at 320, 360, 390 and 412, the strip is top-anchored and its modal hands back only after confirmation is cancelled", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RCM Measures ${world.suffix}`);
    const text = `RCM-03 hello ${world.suffix}`;
    await world.inbound("w1", contact, { text, id: `rcm03-${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w1");
    let messageId = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("b", conversation.id);
                messageId = items.find((item) => item.text === text)?.id ?? "";
                return messageId;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("shell-tabbar")).toHaveCount(0);
    await expect(page.getByTestId("conversation-control-strip")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const viewports = [
        { width: 320, height: 640 },
        { width: 360, height: 800 },
        { width: 390, height: 844 },
        { width: 412, height: 915 },
    ];
    for (const viewport of viewports) {
        await page.setViewportSize(viewport);
        await page.waitForTimeout(200);
        const composer = await boxOf(page, "conversation-composer");
        expect(Math.round(composer.height)).toBeLessThanOrEqual(56);
        const strip = await boxOf(page, "conversation-control-strip");
        expect(Math.round(strip.height)).toBeLessThanOrEqual(39);
        const header = await boxOf(page, "conversation-header");
        expect(Math.abs(strip.y - (header.y + header.height))).toBeLessThanOrEqual(1);
        const row = await boxOf(page, `conversation-message-${messageId}`);
        const bubble = await boxOf(page, `conversation-message-bubble-${messageId}`);
        expect(bubble.width).toBeLessThanOrEqual(row.width * 0.84 + 1);
        expect(bubble.x + bubble.width).toBeLessThanOrEqual(viewport.width + 1);
        const scrollWidth = await page.evaluate(() => document.documentElement.scrollWidth);
        expect(scrollWidth).toBeLessThanOrEqual(viewport.width);
        if (viewport.width === 320) {
            const timeline = await boxOf(page, "conversation-timeline");
            expect(timeline.height).toBeGreaterThanOrEqual(400);
            await page.screenshot({
                path: testInfo.outputPath(`rcm-03-320-${testInfo.project.name}.png`),
            });
        }
    }
    await page.setViewportSize({ width: 390, height: 844 });

    await page.getByTestId("conversation-control-takeover").click();
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-sheet-action")).toBeVisible();
    await expect(page.getByTestId("conversation-control-sheet-action")).toHaveText(
        t("conversation.stripHumanAction"),
    );
    await page.screenshot({
        path: testInfo.outputPath(`rcm-03-control-sheet-${testInfo.project.name}.png`),
    });
    await page.getByTestId("conversation-control-sheet-action").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-handback-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(t("conversation.handbackConfirmTitle"))).toBeVisible();
    await page.getByTestId("conversation-handback-cancel").click();
    await expect(page.getByTestId("conversation-handback-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
    );
});

test("[RCM-04] emoji sheet inserts at the cursor, deletes the whole emoji, reports no results and sends nothing", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org } = await setupWorld(page, harness, api, identity, testInfo.project.name);
    const contact = world.addContact(`RCM Emoji ${world.suffix}`);
    await world.inbound("w2", contact, {
        text: `RCM-04 hello ${world.suffix}`,
        id: `rcm04-${world.suffix}`,
    });
    const conversation = await waitForConversation(world, contact);
    const instance = world.integrations.w2.instance;

    await openConversation(page, openMobile, org.id, conversation.id);
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill("AB");
    await page.keyboard.press("ArrowLeft");

    await page.getByTestId("conversation-composer-emoji").click();
    await expect(page.getByTestId("emoji-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("emoji-sheet-search-input").fill("smile");
    const cell = page.locator('[data-testid^="emoji-sheet-grid-cell-"]').first();
    await expect(cell).toBeVisible({ timeout: LOAD_TIMEOUT });
    const emoji = (await cell.innerText()).trim();
    expect(emoji).not.toBe("");
    await cell.click();
    await expect(page.getByTestId("emoji-sheet")).toBeVisible();
    await page.getByTestId("emoji-sheet-close").click();
    await expect(page.getByTestId("emoji-sheet")).toHaveCount(0, { timeout: LOAD_TIMEOUT });
    await expect(input).toBeFocused();
    await expect(input).toHaveValue(`A${emoji}B`);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-04-emoji-inserted-${testInfo.project.name}.png`),
    });

    await page.getByTestId("conversation-composer-emoji").click();
    await expect(page.getByTestId("emoji-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("emoji-sheet-delete").click();
    await page.getByTestId("emoji-sheet-close").click();
    await expect(page.getByTestId("emoji-sheet")).toHaveCount(0, { timeout: LOAD_TIMEOUT });
    await expect(input).toHaveValue("AB");

    await page.getByTestId("conversation-composer-emoji").click();
    await expect(page.getByTestId("emoji-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("emoji-sheet-search-input").fill("zzzzqqqq");
    await expect(page.getByTestId("emoji-sheet-no-results")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("emoji-sheet-no-results")).toContainText(
        t("conversation.emojiNoResults"),
    );
    await page.getByTestId("emoji-sheet-clear-search").click();
    await expect(page.getByTestId("emoji-sheet-no-results")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("emoji-sheet-close").click();
    await expect(page.getByTestId("emoji-sheet")).toHaveCount(0, { timeout: LOAD_TIMEOUT });
    await expect(input).toHaveValue("AB");

    const outbound = await sink.outbound(instance);
    expect(
        outbound.filter((record) => (record.text ?? "").includes("AB")),
    ).toHaveLength(0);
});

async function viewerScale(page: Page): Promise<number> {
    return page.getByTestId("image-viewer-frame").evaluate((element) => {
        const transform = getComputedStyle(element).transform;
        if (transform === "" || transform === "none") return 1;
        const matrix = transform.match(/matrix\(([^)]+)\)/);
        if (matrix !== null) {
            const parts = (matrix[1] ?? "").split(",").map(Number);
            return Math.hypot(parts[0] ?? 1, parts[1] ?? 0);
        }
        return 1;
    });
}

async function viewerTransform(page: Page): Promise<string> {
    return page.getByTestId("image-viewer-frame").evaluate((element) => {
        return getComputedStyle(element).transform;
    });
}

test("[RCM-05] long file name stays in the column at 320, the viewer zooms, pans, closes by Escape back to the image and by browser back", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RCM Viewer ${world.suffix}`);
    const fileName = `${"f".repeat(116)}.png`;
    await world.inbound("w2", contact, {
        id: `rcm05-image-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName,
            caption: `RCM-05 caption ${world.suffix}`,
            bytes: PNG_BYTES,
        },
    });
    const conversation = await waitForConversation(world, contact);
    let messageId = "";
    let attachmentId = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("b", conversation.id);
                const found = items.find((item) =>
                    attachmentsOf(item).some((attach) => attach.name === fileName),
                );
                messageId = found?.id ?? "";
                attachmentId =
                    found === undefined
                        ? ""
                        : (attachmentsOf(found).find((attach) => attach.name === fileName)?.id ??
                          "");
                return attachmentId;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await page.setViewportSize({ width: 320, height: 640 });
    await page.waitForTimeout(200);
    await expect(page.getByTestId(`attachment-image-${attachmentId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-loading-${attachmentId}`)).toHaveCount(0);
    const row = await boxOf(page, `conversation-message-${messageId}`);
    const bubble = await boxOf(page, `conversation-message-bubble-${messageId}`);
    expect(bubble.width).toBeLessThanOrEqual(row.width * 0.84 + 1);
    expect(bubble.x + bubble.width).toBeLessThanOrEqual(321);
    await expect(page.getByTestId(`attachment-name-${attachmentId}`)).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-05-long-name-320-${testInfo.project.name}.png`),
    });

    await page.getByTestId(`attachment-image-button-${attachmentId}`).click();
    await expect(page.getByTestId("image-viewer")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-image")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-loading")).toHaveCount(0);
    await expect(page.getByTestId("image-viewer-caption")).toHaveText(new RegExp(`^${fileName} · `));
    await expect(page.getByTestId("image-viewer-author")).toContainText(contact.name);

    const stage = await boxOf(page, "image-viewer-stage");
    const center = { x: stage.x + stage.width / 2, y: stage.y + stage.height / 2 };
    await page.mouse.dblclick(center.x, center.y);
    await expect.poll(() => viewerScale(page), { timeout: 5000 }).toBeCloseTo(2.5, 1);
    const beforePan = await viewerTransform(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down();
    await page.mouse.move(center.x + 120, center.y + 80, { steps: 10 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    await expect(page.getByTestId("image-viewer")).toBeVisible();
    const afterPan = await viewerTransform(page);
    expect(afterPan).not.toBe(beforePan);
    await page.screenshot({
        path: testInfo.outputPath(`rcm-05-viewer-pan-${testInfo.project.name}.png`),
    });

    await page.keyboard.press("Escape");
    await expect(page.getByTestId("image-viewer")).toHaveCount(0, { timeout: 5000 });
    await expect(page.getByTestId(`attachment-image-button-${attachmentId}`)).toBeFocused();
    expect(new URL(page.url()).pathname).toContain(conversation.id);

    await page.getByTestId(`attachment-image-button-${attachmentId}`).click();
    await expect(page.getByTestId("image-viewer")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.goBack({ timeout: 5000 }).catch(() => undefined);
    await expect(page.getByTestId("image-viewer")).toHaveCount(0, { timeout: 10_000 });
});
