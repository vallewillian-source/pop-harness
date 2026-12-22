import { deflateSync } from "node:zlib";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test, uniquePart } from "../fixtures/app";
import { installAuthRoutes } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { minimalPdfBytes } from "../../../console/playwright/fixtures/assets";
import { t } from "../../../console/playwright/fixtures/i18n";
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

const LOAD_TIMEOUT = 30_000;
const LIVE_TIMEOUT = 30_000;

const AGENT_AVATAR_BYTES = readFileSync(
    join(
        dirname(fileURLToPath(import.meta.url)),
        "..",
        "..",
        "..",
        "console",
        "playwright",
        "assets",
        "tiny.png",
    ),
);

const RING_EMERALD = { dark: "#34d399", light: "#15803d" } as const;

function rgbOf(hex: string): string {
    const value = hex.replace("#", "");
    const r = Number.parseInt(value.slice(0, 2), 16);
    const g = Number.parseInt(value.slice(2, 4), 16);
    const b = Number.parseInt(value.slice(4, 6), 16);
    return `rgb(${r}, ${g}, ${b})`;
}

async function agentVersion(
    baseUrl: string,
    orgId: string,
    agentId: string,
    token: string,
): Promise<number> {
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}`,
        {
            headers: { authorization: `Bearer ${token}`, accept: "application/json" },
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    if (response.status !== 200) {
        throw new Error(`agent lookup answered HTTP ${response.status}: ${text}`);
    }
    const body = JSON.parse(text) as { version?: unknown };
    return typeof body.version === "number" ? body.version : 1;
}

async function uploadAgentAvatar(
    baseUrl: string,
    orgId: string,
    agentId: string,
    token: string,
    version: number,
    borderColor: string,
): Promise<void> {
    const form = new FormData();
    form.append("file", new Blob([AGENT_AVATAR_BYTES], { type: "image/png" }), "avatar.png");
    form.append("border_color", borderColor);
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}/avatar`,
        {
            method: "PUT",
            headers: {
                authorization: `Bearer ${token}`,
                "if-match": String(version),
            },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    if (response.status !== 200) {
        throw new Error(`agent avatar upload answered HTTP ${response.status}: ${text}`);
    }
}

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

function samplePng(width = 96, height = 64): Buffer {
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

type Rect = {
    x: number;
    y: number;
    width: number;
    height: number;
};

async function boxOf(page: Page, testId: string): Promise<Rect> {
    const locator = page.getByTestId(testId);
    await locator.scrollIntoViewIfNeeded();
    const box = await locator.boundingBox();
    if (box === null) throw new Error(`element has no box: ${testId}`);
    return box;
}

async function rawBox(page: Page, testId: string): Promise<Rect> {
    const box = await page.getByTestId(testId).boundingBox();
    if (box === null) throw new Error(`element has no box: ${testId}`);
    return box;
}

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

async function waitForViewerScale(page: Page, scale: number): Promise<void> {
    await expect.poll(() => viewerScale(page), { timeout: 5000 }).toBeCloseTo(scale, 1);
}

async function openViewer(page: Page, attachmentId: string): Promise<void> {
    await page.getByTestId(`attachment-image-button-${attachmentId}`).click();
    await expect(page.getByTestId("image-viewer")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-image")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-loading")).toHaveCount(0);
    await expect
        .poll(
            () =>
                page.getByTestId("image-viewer").evaluate((element) => {
                    let node: Element | null = element;
                    while (node !== null) {
                        const value = Number.parseFloat(getComputedStyle(node).opacity);
                        if (Number.isFinite(value) && value < 0.99) return value;
                        node = node.parentElement;
                    }
                    return 1;
                }),
            { timeout: 5000 },
        )
        .toBeGreaterThanOrEqual(0.99);
}

async function viewerCenter(page: Page): Promise<{ x: number; y: number }> {
    const box = await boxOf(page, "image-viewer-stage");
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

async function waitMessagesWithAttachments(
    world: ReactivityWorld,
    conversationId: string,
    names: string[],
): Promise<MessageRecord[]> {
    return pollMessages(world, conversationId, (list) => {
        const present = list.flatMap((item) => attachmentsOf(item).map((attach) => attach.name));
        return names.every((name) => present.includes(name));
    });
}

async function attachmentByName(
    items: MessageRecord[],
    name: string,
): Promise<{ attachment: AttachmentJson; message: MessageRecord }> {
    for (const item of items) {
        const found = attachmentsOf(item).find((attach) => attach.name === name);
        if (found !== undefined) return { attachment: found, message: item };
    }
    throw new Error(`attachment not returned by the API: ${name}`);
}


interface AttachmentJson {
    id: string;
    name: string | null;
    mime: string | null;
}

interface ReactionJson {
    emoji: string;
    count: number;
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
    options: { secondOrg?: boolean } = {},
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
    const organizations = [
        {
            org_id: org.tenant,
            name: org.name,
            roles: ["operator"],
        },
    ];
    if (options.secondOrg === true) {
        organizations.push({
            org_id: world.orgs.y.tenant,
            name: world.orgs.y.name,
            roles: ["operator"],
        });
    }
    await installAuthRoutes(
        page.context(),
        {
            sub: operator.sub,
            name: operator.name,
            email: operator.email,
            organizations,
        },
        run.bridgeUrl,
    );
    return { world, org, operator, theme };
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: "w1" | "w2" = "w2",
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

async function pollMessages(
    world: ReactivityWorld,
    conversationId: string,
    check: (items: MessageRecord[]) => boolean,
): Promise<MessageRecord[]> {
    let items: MessageRecord[] = [];
    await expect
        .poll(
            async () => {
                try {
                    items = await world.actions.messages("b", conversationId);
                    return check(items);
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return items;
}

function messageByText(items: MessageRecord[], text: string): MessageRecord {
    const found = items.find((item) => item.text === text);
    if (found === undefined) throw new Error(`message not found: ${text}`);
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

function reactionsOf(message: MessageRecord): ReactionJson[] {
    const raw = message["reactions"];
    if (!Array.isArray(raw)) return [];
    return raw.filter(
        (entry): entry is ReactionJson =>
            typeof entry === "object" &&
            entry !== null &&
            typeof (entry as { emoji?: unknown }).emoji === "string",
    );
}

function unreadOf(record: ConversationRecord): number {
    const value = record["unread"];
    return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function lastReadOf(record: ConversationRecord): string | null {
    const value = record["last_read_message_id"];
    return typeof value === "string" ? value : null;
}

async function openConversation(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    conversationId: string,
): Promise<void> {
    await openMobile(`/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`);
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

async function justifyContentOf(page: Page, testId: string): Promise<string> {
    const value = await page
        .getByTestId(testId)
        .evaluate((element) => getComputedStyle(element).justifyContent);
    if (value === "flow-start") return "flex-start";
    if (value === "flow-end") return "flex-end";
    return value;
}

test("[CNV-01] conversation header shows contact, channel, owner status, back and details", async ({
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
    const contact = world.addContact(`CNV Header ${world.suffix}`);
    const text = `CNV-01 hello ${world.suffix}`;
    await world.inbound("w2", contact, { text, id: `cnv01-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("conversation-header-name")).toHaveText(contact.name);
    await expect(page.getByTestId("conversation-header-channel")).toHaveText(
        t("inbox.channelWhatsapp"),
    );
    await expect(page.getByTestId("conversation-header-status")).toHaveText(
        t("inbox.statusQueued"),
    );
    await expect(page.getByTestId("conversation-header-back")).toHaveAttribute(
        "aria-label",
        t("conversation.backToInbox"),
    );
    await expect(page.getByTestId("conversation-details-link")).toHaveAttribute(
        "aria-label",
        t("conversation.rightTabDetails"),
    );
    await expect(page.getByTestId("conversation-details-link")).toHaveAttribute("role", "link");
    const headerBox = await page.getByTestId("conversation-header").boundingBox();
    expect(headerBox?.height).toBe(56);
    const detailsBox = await page.getByTestId("conversation-details-link").boundingBox();
    expect(detailsBox?.width).toBeGreaterThanOrEqual(44);
    expect(detailsBox?.height).toBeGreaterThanOrEqual(44);
    expect((await page.getByTestId("conversation-details-link").innerText()).trim()).toBe("");
    const nameMetrics = await page.getByTestId("conversation-header-name").evaluate((element) => {
        const style = getComputedStyle(element);
        return {
            fontSize: style.fontSize,
            lineHeight: style.lineHeight,
            fontWeight: style.fontWeight,
        };
    });
    expect(nameMetrics).toEqual({ fontSize: "15px", lineHeight: "20px", fontWeight: "600" });
    const channelBox = await page.getByTestId("conversation-header-channel").boundingBox();
    const statusBox = await page.getByTestId("conversation-header-status").boundingBox();
    expect(channelBox?.x ?? 0).toBeLessThan(statusBox?.x ?? 0);
    await expect(page.getByText(text)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.screenshot({ path: testInfo.outputPath("cnv-01-header.png") });

    await page.getByTestId("conversation-details-link").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/inbox/${conversation.id}/details$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-details-placeholder")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("conversation-details-placeholder-back").click();
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });

    await page.getByTestId("conversation-header-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox$`), {
        timeout: LOAD_TIMEOUT,
    });
});

test("[CNV-02] timeline renders ordered messages with sides, author tags and day separator", async ({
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
    const contact = world.addContact(`CNV Timeline ${world.suffix}`);
    const firstText = `CNV-02 first ${world.suffix}`;
    const secondText = `CNV-02 second ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText, id: `cnv02-a-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, { text: secondText, id: `cnv02-b-${world.suffix}` });
    await pollMessages(world, conversation.id, (items) => items.length >= 2);
    await world.actions.assume("b", conversation.id);
    const humanText = `CNV-02 human reply ${world.suffix}`;
    await world.actions.reply("b", conversation.id, humanText);
    const items = await pollMessages(world, conversation.id, (list) =>
        [firstText, secondText, humanText].every((text) =>
            list.some((item) => item.text === text),
        ),
    );
    const first = messageByText(items, firstText);
    const second = messageByText(items, secondText);
    const human = messageByText(items, humanText);

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId(`conversation-message-${first.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`conversation-message-${second.id}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-message-${human.id}`)).toBeVisible();
    await expect(page.getByText(firstText)).toBeVisible();
    await expect(page.getByText(secondText)).toBeVisible();
    await expect(page.getByText(humanText)).toBeVisible();

    const firstBox = await page.getByText(firstText).boundingBox();
    const secondBox = await page.getByText(secondText).boundingBox();
    const humanBox = await page.getByText(humanText).boundingBox();
    if (firstBox === null || secondBox === null || humanBox === null) {
        throw new Error("timeline messages have no visible box");
    }
    expect(firstBox.y).toBeLessThan(secondBox.y);
    expect(secondBox.y).toBeLessThan(humanBox.y);
    expect(await justifyContentOf(page, `conversation-message-${first.id}`)).toBe("flex-start");
    expect(await justifyContentOf(page, `conversation-message-${second.id}`)).toBe("flex-start");
    expect(await justifyContentOf(page, `conversation-message-${human.id}`)).toBe("flex-end");

    await expect(page.getByText(t("conversation.authorClientTag"), { exact: true })).toHaveCount(2);
    await expect(page.getByText(t("conversation.authorHumanTag"), { exact: true })).toHaveCount(1);
    await expect(page.getByText("Today", { exact: true })).toBeVisible();
    await page.screenshot({
        path: testInfo.outputPath(`conversation-${testInfo.project.name}.png`),
    });
});

test("[CNV-03] timeline renders image and file attachments and downloads through the platform", async ({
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
    const contact = world.addContact(`CNV Attachments ${world.suffix}`);
    const introText = `CNV-03 intro ${world.suffix}`;
    await world.inbound("w2", contact, { text: introText, id: `cnv03-intro-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    const imageCaption = `CNV-03 image caption ${world.suffix}`;
    await world.inbound("w2", contact, {
        id: `cnv03-image-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: "cnv-three.png",
            caption: imageCaption,
            bytes: PNG_BYTES,
        },
    });
    const documentCaption = `CNV-03 document caption ${world.suffix}`;
    await world.inbound("w2", contact, {
        id: `cnv03-doc-${world.suffix}`,
        document: {
            mimetype: "application/pdf",
            fileName: "cnv-three.pdf",
            bytes: minimalPdfBytes("CNV-03 document"),
        },
        text: documentCaption,
    });
    const items = await pollMessages(world, conversation.id, (list) => {
        const names = list.flatMap((item) => attachmentsOf(item).map((attach) => attach.name));
        return names.includes("cnv-three.png") && names.includes("cnv-three.pdf");
    });
    const imageAttachment = items
        .flatMap((item) => attachmentsOf(item))
        .find((attach) => attach.name === "cnv-three.png");
    const fileAttachment = items
        .flatMap((item) => attachmentsOf(item))
        .find((attach) => attach.name === "cnv-three.pdf");
    if (imageAttachment === undefined || fileAttachment === undefined) {
        throw new Error("seeded attachments were not returned by the API");
    }

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(imageCaption)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText(documentCaption)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`attachment-image-${imageAttachment.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-button-${imageAttachment.id}`)).toBeVisible();
    await expect(page.getByTestId(`attachment-file-${fileAttachment.id}`)).toBeVisible();
    await expect(page.getByTestId(`attachment-name-${imageAttachment.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`attachment-download-${imageAttachment.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`attachment-name-${fileAttachment.id}`)).toHaveText(
        "cnv-three.pdf",
    );
    await expect(page.getByTestId(`attachment-image-loading-${imageAttachment.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`attachment-image-${imageAttachment.id}`)).toBeVisible();
    const imageMessage = items.find((item) =>
        attachmentsOf(item).some((attach) => attach.id === imageAttachment.id),
    );
    if (imageMessage === undefined) {
        throw new Error("image message was not returned by the API");
    }
    const imageBox = await page.getByTestId(`attachment-image-${imageAttachment.id}`).boundingBox();
    const rowBox = await page.getByTestId(`conversation-message-${imageMessage.id}`).boundingBox();
    const bubbleBox = await page
        .getByTestId(`conversation-message-bubble-${imageMessage.id}`)
        .boundingBox();
    if (imageBox === null || rowBox === null || bubbleBox === null) {
        throw new Error("image attachment has no box");
    }
    expect(imageBox.width).toBeLessThanOrEqual(240);
    expect(imageBox.height).toBeGreaterThanOrEqual(120);
    expect(imageBox.height).toBeLessThanOrEqual(320);
    expect(bubbleBox.width).toBeLessThanOrEqual(rowBox.width * 0.84 + 1);
    expect(bubbleBox.x + bubbleBox.width).toBeLessThanOrEqual(rowBox.x + rowBox.width + 1);

    await page.screenshot({
        path: testInfo.outputPath(`conversation-attachments-${testInfo.project.name}.png`),
    });
    const [fileDownload] = await Promise.all([
        page.waitForEvent("download", { timeout: LOAD_TIMEOUT }),
        page.getByTestId(`attachment-download-${fileAttachment.id}`).click(),
    ]);
    expect(fileDownload.suggestedFilename()).toBe("cnv-three.pdf");

    await page.getByTestId(`attachment-image-button-${imageAttachment.id}`).click();
    await expect(page.getByTestId("image-viewer")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-author")).toContainText(contact.name);
    await expect(page.getByTestId("image-viewer-caption")).toHaveText(
        /^cnv-three\.png · /,
    );
    await expect(page.getByTestId("image-viewer-image")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-loading")).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`conversation-viewer-${testInfo.project.name}.png`),
    });
    const [imageDownload] = await Promise.all([
        page.waitForEvent("download", { timeout: LOAD_TIMEOUT }),
        page.getByTestId("image-viewer-download").click(),
    ]);
    expect(imageDownload.suggestedFilename()).toBe("cnv-three.png");
    await page.getByTestId("image-viewer-close").click();
    await expect(page.getByTestId("image-viewer")).toHaveCount(0);
    await expect(page.getByTestId(`attachment-image-button-${imageAttachment.id}`)).toBeFocused();
});

test("[CNV-04] timeline displays reaction pills without reaction controls", async ({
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
    const contact = world.addContact(`CNV Reactions ${world.suffix}`);
    const externalId = `cnv04-msg-${world.suffix}`;
    const text = `CNV-04 reaction target ${world.suffix}`;
    await world.inbound("w2", contact, { id: externalId, text });
    const conversation = await waitForConversation(world, contact);
    const initial = await pollMessages(world, conversation.id, (items) => items.length >= 1);
    const target = messageByText(initial, text);
    await world.actions.assume("b", conversation.id);
    await world.actions.react("b", conversation.id, target.id, "👍");
    await world.inbound("w2", contact, {
        id: `cnv04-react-${world.suffix}`,
        reaction: {
            targetId: externalId,
            targetFromMe: false,
            emoji: "❤️",
            senderTimestampMs: Date.now(),
        },
    });
    await pollMessages(world, conversation.id, (items) => {
        const message = items.find((item) => item.id === target.id);
        if (message === undefined) return false;
        const emojis = reactionsOf(message).map((group) => group.emoji);
        return emojis.includes("👍") && emojis.includes("❤️");
    });

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    const pill = page.getByTestId(`reaction-pill-${target.id}`);
    await expect(pill).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(pill).toContainText("👍 1");
    await expect(pill).toContainText("❤️ 1");
    await expect(pill).toContainText(t("conversation.reactions.total", { count: 2 }));
    await expect(pill).toHaveAttribute(
        "aria-label",
        /2 reactions: .*(👍 1.*❤️ 1|❤️ 1.*👍 1)/,
    );
    await expect(
        page.getByRole("button", { name: t("conversation.reactions.trigger"), exact: true }),
    ).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`conversation-reactions-${testInfo.project.name}.png`),
    });
});

test("[CNV-05] live message arrives from the org stream and the read marker advances", async ({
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
    const contact = world.addContact(`CNV Live ${world.suffix}`);
    const firstText = `CNV-05 first ${world.suffix}`;
    const secondText = `CNV-05 second ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText, id: `cnv05-a-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, { text: secondText, id: `cnv05-b-${world.suffix}` });
    const initial = await pollMessages(world, conversation.id, (items) => items.length >= 2);
    const second = messageByText(initial, secondText);
    const before = await world.actions.conversation("b", conversation.id);
    const initialUnread = unreadOf(before);
    expect(initialUnread).toBeGreaterThan(0);

    const streamUrls: string[] = [];
    page.on("request", (request) => {
        if (request.url().includes(`/admin/v1/orgs/${org.id}/events`)) {
            streamUrls.push(request.url());
        }
    });
    const firstRead = page.waitForRequest(
        (request) =>
            request.method() === "POST" &&
            request.url().includes(`/conversations/${conversation.id}/read`),
        { timeout: LOAD_TIMEOUT },
    );
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(firstText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText(secondText)).toBeVisible();
    await expect(
        page.getByText(t("conversation.unreadDivider", { count: initialUnread }), {
            exact: true,
        }),
    ).toBeVisible();
    await expect(page.getByTestId("conversation-unread-divider")).toBeVisible();
    await firstRead;
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversation.id);
                return {
                    unread: unreadOf(detail),
                    lastRead: lastReadOf(detail),
                };
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toEqual({ unread: 0, lastRead: second.id });

    const liveText = `CNV-05 live ${world.suffix}`;
    await world.inbound("w2", contact, { text: liveText, id: `cnv05-live-${world.suffix}` });
    await expect(page.getByText(liveText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    let liveId = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("b", conversation.id);
                const found = items.find((item) => item.text === liveText);
                liveId = found?.id ?? "";
                return liveId;
            },
            { timeout: LIVE_TIMEOUT },
        )
        .not.toBe("");
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversation.id);
                return {
                    unread: unreadOf(detail),
                    lastRead: lastReadOf(detail),
                };
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toEqual({ unread: 0, lastRead: liveId });
    expect(streamUrls).toHaveLength(1);
    await page.screenshot({
        path: testInfo.outputPath(`conversation-live-${testInfo.project.name}.png`),
    });
});

test("[CNV-08] assistant photo appears in the bubble, control strip and details and is cleared on organization switch", async ({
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
        { secondOrg: true },
    );
    const contact = world.addContact(`CNV Photo ${world.suffix}`);
    const agentId = world.integrations.w1.agentId;
    if (agentId === null) throw new Error("assistant line has no agent");
    const version = await agentVersion(
        harness.baseUrl,
        org.id,
        agentId,
        harness.globalToken,
    );
    await uploadAgentAvatar(
        harness.baseUrl,
        org.id,
        agentId,
        harness.globalToken,
        version,
        "emerald",
    );
    const marker = `assistant photo ${world.suffix}`;
    await world.inbound("w1", contact, { text: marker });
    const conversation = await waitForConversation(world, contact, "w1");
    let agentMessageId = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("m", conversation.id);
                const found = items.find((item) =>
                    (item.text ?? "").includes(`Stub reply: ${marker}`),
                );
                agentMessageId = found?.id ?? "";
                return `${agentMessageId}|${items
                    .map((item) => `${item.origin}:${item.text}`)
                    .join(" | ")}`;
            },
            { timeout: 15_000 },
        )
        .toContain(`Stub reply: ${marker}`);

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    const bubbleAvatar = page.getByTestId(`conversation-message-avatar-${agentMessageId}`);
    await expect(bubbleAvatar).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(bubbleAvatar.locator("img")).toHaveAttribute("src", /^blob:/, {
        timeout: LOAD_TIMEOUT,
    });
    const bubbleRing = await bubbleAvatar.evaluate((element) =>
        getComputedStyle(element).borderColor,
    );
    expect(bubbleRing).toBe(rgbOf(RING_EMERALD[theme]));

    await expect(page.getByTestId("conversation-control-avatar")).toHaveCount(0);
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const stripAvatar = page.getByTestId("conversation-control-avatar");
    await expect(stripAvatar).toBeVisible();
    await expect(stripAvatar.locator("img")).toHaveAttribute("src", /^blob:/, {
        timeout: LOAD_TIMEOUT,
    });
    const stripRing = await stripAvatar.evaluate((element) =>
        getComputedStyle(element).borderColor,
    );
    expect(stripRing).toBe(rgbOf(RING_EMERALD[theme]));
    await page.screenshot({
        path: testInfo.outputPath(`conversation-assistant-photo-${theme}.png`),
    });
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });

    await page.getByTestId("conversation-details-link").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/inbox/${conversation.id}/details$`),
        { timeout: LOAD_TIMEOUT },
    );
    const detailsAvatar = page.getByTestId("details-owner-avatar");
    await expect(detailsAvatar).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(detailsAvatar.locator("img")).toHaveAttribute("src", /^blob:/, {
        timeout: LOAD_TIMEOUT,
    });
    const detailsRing = await detailsAvatar.evaluate((element) =>
        getComputedStyle(element).borderColor,
    );
    expect(detailsRing).toBe(rgbOf(RING_EMERALD[theme]));
    await page.screenshot({
        path: testInfo.outputPath(`details-assistant-photo-${theme}.png`),
    });

    const secondOrg = world.orgs.y;
    await openMobile(`/orgs/${encodeURIComponent(org.id)}/account`);
    await expect(page.getByTestId("account-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("account-org-row").click();
    await expect(page.getByTestId("org-switcher-sheet")).toBeVisible();
    await expect(page.getByTestId(`org-option-${secondOrg.tenant}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId(`org-option-${secondOrg.tenant}`).click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${secondOrg.id}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("inbox-placeholder")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.locator('img[src^="blob:"]')).toHaveCount(0);
    await expect(page.getByTestId("conversation-control-avatar")).toHaveCount(0);
    await expect(page.getByTestId("details-owner-avatar")).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`org-switch-no-avatar-${theme}.png`),
    });
});

test("[CNV-13] viewer toggles controls, zooms on double click and wheel, pans only zoomed and closes by Escape, drag and X", async ({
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
    const contact = world.addContact(`CNV Viewer ${world.suffix}`);
    const fileName = "viewer-photo.png";
    await world.inbound("w2", contact, {
        id: `cnv13-image-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName,
            caption: `CNV-13 caption ${world.suffix}`,
            bytes: samplePng(400, 300),
        },
    });
    const conversation = await waitForConversation(world, contact);
    const items = await waitMessagesWithAttachments(world, conversation.id, [fileName]);
    const image = await attachmentByName(items, fileName);

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId(`attachment-image-${image.attachment.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-loading-${image.attachment.id}`)).toHaveCount(0);

    await openViewer(page, image.attachment.id);
    const background = await page
        .getByTestId("image-viewer")
        .evaluate((element) => getComputedStyle(element).backgroundColor);
    expect(background).toBe("rgb(16, 18, 20)");
    const closeBox = await boxOf(page, "image-viewer-close");
    const downloadBox = await boxOf(page, "image-viewer-download");
    expect(Math.round(closeBox.width)).toBe(44);
    expect(Math.round(closeBox.height)).toBe(44);
    expect(Math.round(downloadBox.width)).toBe(44);
    expect(Math.round(downloadBox.height)).toBe(44);
    await expect(page.getByTestId("image-viewer-caption")).toHaveText(/^viewer-photo\.png · /);
    await expect(page.getByTestId("image-viewer-author")).toContainText(contact.name);
    await page.screenshot({
        path: testInfo.outputPath(`viewer-controls-${testInfo.project.name}.png`),
    });

    const center = await viewerCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId("image-viewer-topbar")).toHaveCount(0, { timeout: 3000 });
    await page.waitForTimeout(350);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId("image-viewer-topbar")).toBeVisible({ timeout: 3000 });

    await page.mouse.dblclick(center.x, center.y);
    await waitForViewerScale(page, 2.5);
    await page.screenshot({
        path: testInfo.outputPath(`viewer-zoomed-${testInfo.project.name}.png`),
    });
    await page.mouse.dblclick(center.x, center.y);
    await waitForViewerScale(page, 1);

    await page.mouse.move(center.x, center.y);
    await page.mouse.wheel(0, -400);
    await expect.poll(() => viewerScale(page), { timeout: 3000 }).toBeGreaterThan(1);
    await page.mouse.wheel(0, 1000);
    await waitForViewerScale(page, 1);

    await page.mouse.move(center.x, center.y - 100);
    await page.mouse.down();
    await page.mouse.move(center.x, center.y + 180, { steps: 8 });
    await page.mouse.up();
    await expect(page.getByTestId("image-viewer")).toHaveCount(0, { timeout: 3000 });
    await expect(page.getByTestId(`attachment-image-button-${image.attachment.id}`)).toBeFocused();

    await openViewer(page, image.attachment.id);
    await page.mouse.dblclick(center.x, center.y);
    await waitForViewerScale(page, 2.5);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down();
    await page.mouse.move(center.x, center.y + 200, { steps: 8 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    await expect(page.getByTestId("image-viewer")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("image-viewer")).toHaveCount(0, { timeout: 3000 });
    await expect(page.getByTestId(`attachment-image-button-${image.attachment.id}`)).toBeFocused();

    await openViewer(page, image.attachment.id);
    await page.getByTestId("image-viewer-close").click();
    await expect(page.getByTestId("image-viewer")).toHaveCount(0);
    await expect(page.getByTestId(`attachment-image-button-${image.attachment.id}`)).toBeFocused();
});

test("[CNV-09] long file name and 60-character author keep the bubble within 84% of the column at 320, 360, 390 and 412", async ({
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
    const longAuthor = "A".repeat(60);
    const contact = world.addContact(longAuthor);
    const longImageName = `${"f".repeat(116)}.png`;
    const longFileName = `${"d".repeat(116)}.pdf`;
    const imageCaption = `CNV-09 caption ${world.suffix}`;
    await world.inbound("w2", contact, {
        id: `cnv09-image-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: longImageName,
            caption: imageCaption,
            bytes: PNG_BYTES,
        },
    });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, {
        id: `cnv09-doc-${world.suffix}`,
        document: {
            mimetype: "application/pdf",
            fileName: longFileName,
            bytes: minimalPdfBytes("CNV-09 document"),
        },
    });
    const items = await waitMessagesWithAttachments(world, conversation.id, [
        longImageName,
        longFileName,
    ]);
    const image = await attachmentByName(items, longImageName);
    const file = await attachmentByName(items, longFileName);

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId(`attachment-image-${image.attachment.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-loading-${image.attachment.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`attachment-file-${file.attachment.id}`)).toBeVisible();

    const viewports = [
        { width: 320, height: 640 },
        { width: 360, height: 800 },
        { width: 390, height: 844 },
        { width: 412, height: 915 },
    ];
    for (const viewport of viewports) {
        await page.setViewportSize(viewport);
        await page.waitForTimeout(120);
        for (const messageId of [image.message.id, file.message.id]) {
            const row = await boxOf(page, `conversation-message-${messageId}`);
            const container = await boxOf(page, `conversation-message-container-${messageId}`);
            const bubble = await boxOf(page, `conversation-message-bubble-${messageId}`);
            expect(container.width).toBeLessThanOrEqual(row.width * 0.84 + 1);
            expect(bubble.width).toBeLessThanOrEqual(row.width * 0.84 + 1);
            expect(container.x).toBeGreaterThanOrEqual(row.x - 1);
            expect(container.x + container.width).toBeLessThanOrEqual(row.x + row.width + 1);
            expect(bubble.x).toBeGreaterThanOrEqual(row.x - 1);
            expect(bubble.x + bubble.width).toBeLessThanOrEqual(row.x + row.width + 1);
            expect(bubble.x + bubble.width).toBeLessThanOrEqual(viewport.width + 1);
            expect(bubble.width).toBeGreaterThan(100);
            const author = await boxOf(page, `conversation-message-author-${messageId}`);
            expect(author.height).toBeLessThan(32);
            expect(author.x + author.width).toBeLessThanOrEqual(bubble.x + bubble.width + 1);
        }
        const imageBox = await boxOf(page, `attachment-image-${image.attachment.id}`);
        const imageBubble = await boxOf(page, `conversation-message-bubble-${image.message.id}`);
        expect(imageBox.width).toBeLessThanOrEqual(240);
        expect(imageBox.width).toBeLessThanOrEqual(imageBubble.width);
        expect(imageBox.height).toBeGreaterThanOrEqual(120);
        expect(imageBox.height).toBeLessThanOrEqual(320);
        expect(imageBox.x + imageBox.width).toBeLessThanOrEqual(imageBubble.x + imageBubble.width + 1);
        const fileName = await boxOf(page, `attachment-name-${file.attachment.id}`);
        const fileBubble = await boxOf(page, `conversation-message-bubble-${file.message.id}`);
        expect(fileName.width).toBeLessThan(fileBubble.width);
        expect(fileName.x + fileName.width).toBeLessThanOrEqual(fileBubble.x + fileBubble.width + 1);
        await expect(page.getByTestId(`attachment-name-${image.attachment.id}`)).toHaveCount(0);
    }
    await expect(page.getByTestId(`attachment-name-${file.attachment.id}`)).toHaveText(longFileName);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({
        path: testInfo.outputPath(`conversation-long-names-${testInfo.project.name}.png`),
    });
});

test("[CNV-10] image loading, error and retry work in the bubble and in the viewer", async ({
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
    const contact = world.addContact(`CNV States ${world.suffix}`);
    const fileName = "states.png";
    await world.inbound("w2", contact, {
        id: `cnv10-image-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName,
            caption: `CNV-10 caption ${world.suffix}`,
            bytes: PNG_BYTES,
        },
    });
    const conversation = await waitForConversation(world, contact);
    const items = await waitMessagesWithAttachments(world, conversation.id, [fileName]);
    const image = await attachmentByName(items, fileName);
    const attachmentId = image.attachment.id;

    let mode: "slow-fail" | "ok" = "slow-fail";
    await page.route(
        (url) => url.pathname.endsWith(`/attachments/${attachmentId}`),
        async (route) => {
            if (mode === "slow-fail") {
                await new Promise((resolve) => setTimeout(resolve, 900));
                await route.fulfill({
                    status: 500,
                    contentType: "text/plain",
                    body: "image unavailable",
                });
                return;
            }
            await route.continue();
        },
    );

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId(`attachment-image-loading-${attachmentId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-error-${attachmentId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText("Could not load the image")).toBeVisible();
    await expect(
        page.getByTestId(`attachment-image-retry-${attachmentId}`),
    ).toHaveText("Try again");
    const errorBox = await boxOf(page, `attachment-image-error-${attachmentId}`);
    expect(errorBox.height).toBe(120);
    expect(errorBox.width).toBeLessThanOrEqual(240);
    await page.screenshot({
        path: testInfo.outputPath(`conversation-image-error-${testInfo.project.name}.png`),
    });

    mode = "ok";
    await page.getByTestId(`attachment-image-retry-${attachmentId}`).click();
    await expect(page.getByTestId(`attachment-image-${attachmentId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`attachment-image-loading-${attachmentId}`)).toHaveCount(0);
    await expect(page.getByTestId(`attachment-image-error-${attachmentId}`)).toHaveCount(0);

    await page.evaluate(() => {
        const scope = globalThis as unknown as {
            __rcm04IntersectionObserver?: typeof IntersectionObserver;
        };
        scope.__rcm04IntersectionObserver = IntersectionObserver;
        const Original = IntersectionObserver;
        IntersectionObserver = class extends Original {
            constructor(
                callback: IntersectionObserverCallback,
                options?: IntersectionObserverInit,
            ) {
                super((entries, observer) => {
                    setTimeout(() => callback(entries, observer), 450);
                }, options);
            }
        };
    });
    await page.getByTestId(`attachment-image-button-${attachmentId}`).click();
    await expect(page.getByTestId("image-viewer")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-loading")).toBeVisible();
    await page.evaluate(() => {
        const scope = globalThis as unknown as {
            __rcm04IntersectionObserver?: typeof IntersectionObserver;
        };
        if (scope.__rcm04IntersectionObserver !== undefined) {
            IntersectionObserver = scope.__rcm04IntersectionObserver;
        }
    });
    await expect(page.getByTestId("image-viewer-image")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-loading")).toHaveCount(0);

    await page.evaluate(() => {
        const scope = globalThis as unknown as {
            __rcm04CreateObjectURL?: typeof URL.createObjectURL;
        };
        scope.__rcm04CreateObjectURL = URL.createObjectURL;
        URL.createObjectURL = (() => null) as unknown as typeof URL.createObjectURL;
    });
    await page.getByTestId("image-viewer-close").click();
    await expect(page.getByTestId("image-viewer")).toHaveCount(0);
    await page.getByTestId(`attachment-image-button-${attachmentId}`).click();
    await expect(page.getByTestId("image-viewer-error")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText("Could not load the image")).toBeVisible();
    await expect(page.getByTestId("image-viewer-retry")).toHaveText("Try again");
    await page.screenshot({
        path: testInfo.outputPath(`viewer-image-error-${testInfo.project.name}.png`),
    });
    await page.evaluate(() => {
        const scope = globalThis as unknown as {
            __rcm04CreateObjectURL?: typeof URL.createObjectURL;
        };
        if (scope.__rcm04CreateObjectURL !== undefined) {
            URL.createObjectURL = scope.__rcm04CreateObjectURL;
        }
    });
    await page.getByTestId("image-viewer-retry").click();
    await expect(page.getByTestId("image-viewer-image")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("image-viewer-error")).toHaveCount(0);
    await expect(page.getByTestId("image-viewer-loading")).toHaveCount(0);
    await page.getByTestId("image-viewer-close").click();
    await expect(page.getByTestId("image-viewer")).toHaveCount(0);
});

test("[CNV-11] caption below images, two images stacked with 4 between and a mixed image and PDF attachment", async ({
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
    const contact = world.addContact(`CNV Mixed ${world.suffix}`);
    const firstImageName = `cnv11-first-${world.suffix}.png`;
    const secondImageName = `cnv11-second-${world.suffix}.png`;
    const mixedImageName = `cnv11-mixed-${world.suffix}.png`;
    const mixedPdfName = `cnv11-mixed-${world.suffix}.pdf`;
    const caption = `CNV-11 caption ${world.suffix}`;
    await world.inbound("w2", contact, {
        id: `cnv11-first-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: firstImageName,
            caption,
            bytes: samplePng(400, 300),
        },
    });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, {
        id: `cnv11-second-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: secondImageName,
            bytes: samplePng(300, 400),
        },
    });
    await world.inbound("w2", contact, {
        id: `cnv11-mixed-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: mixedImageName,
            bytes: PNG_BYTES,
        },
    });
    await world.inbound("w2", contact, {
        id: `cnv11-pdf-${world.suffix}`,
        document: {
            mimetype: "application/pdf",
            fileName: mixedPdfName,
            bytes: minimalPdfBytes("CNV-11 mixed document"),
        },
    });
    const items = await waitMessagesWithAttachments(world, conversation.id, [
        firstImageName,
        secondImageName,
        mixedImageName,
        mixedPdfName,
    ]);
    const firstImage = await attachmentByName(items, firstImageName);
    const secondImage = await attachmentByName(items, secondImageName);
    const mixedImage = await attachmentByName(items, mixedImageName);
    const mixedPdf = await attachmentByName(items, mixedPdfName);

    await page.route(
        new RegExp(`/conversations/${conversation.id}/messages\?`),
        async (route) => {
            if (route.request().method() !== "GET") {
                await route.continue();
                return;
            }
            const response = await route.fetch();
            const body = (await response.json()) as Record<string, unknown>;
            const rawItems = Array.isArray(body.items) ? body.items : [];
            const messages = rawItems.filter(
                (entry): entry is Record<string, unknown> =>
                    typeof entry === "object" && entry !== null,
            );
            const attachmentsOfRaw = (message: Record<string, unknown> | undefined) =>
                message !== undefined && Array.isArray(message.attachments)
                    ? (message.attachments as Array<Record<string, unknown>>)
                    : [];
            const hasName = (message: Record<string, unknown>, name: string) =>
                attachmentsOfRaw(message).some((attach) => attach.name === name);
            const firstMessage = messages.find((entry) => hasName(entry, firstImageName));
            const secondMessage = messages.find((entry) => hasName(entry, secondImageName));
            const mixedMessage = messages.find((entry) => hasName(entry, mixedImageName));
            const pdfMessage = messages.find((entry) => hasName(entry, mixedPdfName));
            if (
                firstMessage === undefined ||
                secondMessage === undefined ||
                mixedMessage === undefined ||
                pdfMessage === undefined
            ) {
                await route.fulfill({ response, json: body });
                return;
            }
            firstMessage.attachments = [
                ...attachmentsOfRaw(firstMessage),
                ...attachmentsOfRaw(secondMessage),
            ];
            mixedMessage.attachments = [
                ...attachmentsOfRaw(mixedMessage),
                ...attachmentsOfRaw(pdfMessage),
            ];
            body.items = messages.filter(
                (entry) => entry !== secondMessage && entry !== pdfMessage,
            );
            await route.fulfill({ response, json: body });
        },
    );

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    for (const id of [
        firstImage.attachment.id,
        secondImage.attachment.id,
        mixedImage.attachment.id,
    ]) {
        await page.getByTestId(`attachment-image-button-${id}`).scrollIntoViewIfNeeded();
        await expect(page.getByTestId(`attachment-image-${id}`)).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expect(page.getByTestId(`attachment-image-loading-${id}`)).toHaveCount(0);
    }
    await page.getByTestId(`attachment-file-${mixedPdf.attachment.id}`).scrollIntoViewIfNeeded();
    await expect(page.getByTestId(`attachment-file-${mixedPdf.attachment.id}`)).toBeVisible();

    const firstBubble = page.getByTestId(`conversation-message-bubble-${firstImage.message.id}`);
    const secondBubble = page.getByTestId(`conversation-message-bubble-${mixedImage.message.id}`);
    await expect(firstBubble.getByTestId(`attachment-image-card-${firstImage.attachment.id}`)).toBeVisible();
    await expect(firstBubble.getByTestId(`attachment-image-card-${secondImage.attachment.id}`)).toBeVisible();
    await expect(firstBubble.getByTestId(`attachment-caption-${firstImage.attachment.id}`)).toHaveText(
        caption,
    );
    await expect(firstBubble.getByTestId(`attachment-name-${firstImage.attachment.id}`)).toHaveCount(0);
    await expect(firstBubble.getByTestId(`attachment-download-${firstImage.attachment.id}`)).toHaveCount(0);
    await expect(secondBubble.getByTestId(`attachment-image-card-${mixedImage.attachment.id}`)).toBeVisible();
    await expect(secondBubble.getByTestId(`attachment-file-${mixedPdf.attachment.id}`)).toBeVisible();
    await expect(secondBubble.getByTestId(`attachment-name-${mixedPdf.attachment.id}`)).toHaveText(
        mixedPdfName,
    );
    await expect(secondBubble.getByTestId(`attachment-download-${mixedPdf.attachment.id}`)).toBeVisible();
    await expect(secondBubble.getByTestId(`attachment-name-${mixedImage.attachment.id}`)).toHaveCount(0);
    await expect(secondBubble.getByTestId(`attachment-download-${mixedImage.attachment.id}`)).toHaveCount(0);

    await firstBubble.scrollIntoViewIfNeeded();
    const firstBox = await rawBox(page, `attachment-image-button-${firstImage.attachment.id}`);
    const secondBox = await rawBox(page, `attachment-image-button-${secondImage.attachment.id}`);
    const captionBox = await rawBox(page, `attachment-caption-${firstImage.attachment.id}`);
    const gap = secondBox.y - (firstBox.y + firstBox.height);
    expect(Math.abs(gap - 4)).toBeLessThanOrEqual(1);
    expect(captionBox.y).toBeGreaterThanOrEqual(secondBox.y + secondBox.height - 1);
    expect(Math.abs(captionBox.width - firstBox.width)).toBeLessThanOrEqual(1);
    const rowBox = await rawBox(page, `conversation-message-${firstImage.message.id}`);
    const bubbleBox = await rawBox(page, `conversation-message-bubble-${firstImage.message.id}`);
    expect(bubbleBox.width).toBeLessThanOrEqual(rowBox.width * 0.84 + 1);
    await page.screenshot({
        path: testInfo.outputPath(`conversation-mixed-${testInfo.project.name}.png`),
    });
});

test("[CNV-12] image bubbles and viewer capture the R8 and R9 layout at 320, 360 and 390 with measurements", async ({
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
    const groupAuthor = "Grupo Familia Souza - Mariana Almeida Castro e Convidados".padEnd(
        60,
        "x",
    );
    const contact = world.addContact(groupAuthor);
    const landscapeName = `landscape-${world.suffix}.png`;
    const portraitName = `portrait-${world.suffix}.png`;
    const longName = `${"f".repeat(116)}.png`;
    const groupName = `group-photo-${world.suffix}.png`;
    const brokenName = `broken-${world.suffix}.png`;
    const landscapeCaption = `Storefront photo ${world.suffix}`;
    await world.inbound("w2", contact, {
        id: `cnv12-landscape-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: landscapeName,
            caption: landscapeCaption,
            bytes: samplePng(400, 300),
        },
    });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, {
        id: `cnv12-portrait-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: portraitName,
            bytes: samplePng(300, 400),
        },
    });
    await world.inbound("w2", contact, {
        id: `cnv12-long-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: longName,
            bytes: samplePng(320, 240),
        },
    });
    await world.inbound("w2", contact, {
        id: `cnv12-group-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: groupName,
            bytes: samplePng(200, 200),
        },
    });
    await world.inbound("w2", contact, {
        id: `cnv12-broken-${world.suffix}`,
        image: {
            mimetype: "image/png",
            fileName: brokenName,
            bytes: PNG_BYTES,
        },
    });
    const items = await waitMessagesWithAttachments(world, conversation.id, [
        landscapeName,
        portraitName,
        longName,
        groupName,
        brokenName,
    ]);
    const landscape = await attachmentByName(items, landscapeName);
    const portrait = await attachmentByName(items, portraitName);
    const long = await attachmentByName(items, longName);
    const group = await attachmentByName(items, groupName);
    const broken = await attachmentByName(items, brokenName);

    await page.route(
        (url) => url.pathname.endsWith(`/attachments/${broken.attachment.id}`),
        async (route) => {
            await route.fulfill({ status: 500, contentType: "text/plain", body: "broken" });
        },
    );

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    for (const item of [landscape, portrait, long, group]) {
        await page
            .getByTestId(`attachment-image-button-${item.attachment.id}`)
            .scrollIntoViewIfNeeded();
        await expect(page.getByTestId(`attachment-image-${item.attachment.id}`)).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expect(
            page.getByTestId(`attachment-image-loading-${item.attachment.id}`),
        ).toHaveCount(0);
    }
    await page.getByTestId(`attachment-image-card-${broken.attachment.id}`).scrollIntoViewIfNeeded();
    await expect(page.getByTestId(`attachment-image-error-${broken.attachment.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const viewports = [
        { width: 320, height: 640 },
        { width: 360, height: 800 },
        { width: 390, height: 844 },
    ];
    const measurements: Record<string, unknown> = {};
    const shot = async (name: string) => {
        await page.screenshot({ path: testInfo.outputPath(`${name}-${theme}.png`) });
    };
    const measureCase = async (attachmentId: string, messageId: string) => {
        const row = await rawBox(page, `conversation-message-${messageId}`);
        const bubble = await rawBox(page, `conversation-message-bubble-${messageId}`);
        expect(bubble.width).toBeLessThanOrEqual(row.width * 0.84 + 1);
        expect(bubble.x + bubble.width).toBeLessThanOrEqual(row.x + row.width + 1);
        const imageButton = await rawBox(page, `attachment-image-button-${attachmentId}`);
        expect(imageButton.width).toBeLessThanOrEqual(240);
        expect(imageButton.height).toBeGreaterThanOrEqual(120);
        expect(imageButton.height).toBeLessThanOrEqual(320);
        expect(imageButton.x + imageButton.width).toBeLessThanOrEqual(bubble.x + bubble.width + 1);
        const image = await rawBox(page, `attachment-image-${attachmentId}`);
        return {
            column: {
                x: Math.round(row.x * 10) / 10,
                width: Math.round(row.width * 10) / 10,
                maxBubbleWidth: Math.round(row.width * 0.84 * 10) / 10,
            },
            bubble: {
                x: Math.round(bubble.x * 10) / 10,
                width: Math.round(bubble.width * 10) / 10,
                height: Math.round(bubble.height * 10) / 10,
            },
            imageButton: {
                width: Math.round(imageButton.width * 10) / 10,
                height: Math.round(imageButton.height * 10) / 10,
            },
            image: {
                width: Math.round(image.width * 10) / 10,
                height: Math.round(image.height * 10) / 10,
            },
        };
    };

    for (const viewport of viewports) {
        await page.setViewportSize(viewport);
        await page.waitForTimeout(150);
        const size = `${viewport.width}x${viewport.height}`;
        const cases: Array<{
            key: string;
            item: Awaited<ReturnType<typeof attachmentByName>>;
        }> = [
            { key: "landscape", item: landscape },
            { key: "portrait", item: portrait },
            { key: "long-filename", item: long },
            { key: "group-author", item: group },
        ];
        const measured: Record<string, unknown> = {};
        for (const entry of cases) {
            await page
                .getByTestId(`attachment-image-button-${entry.item.attachment.id}`)
                .scrollIntoViewIfNeeded();
            await page.waitForTimeout(80);
            await shot(`bubble-${entry.key}-${size}`);
            measured[entry.key] = await measureCase(
                entry.item.attachment.id,
                entry.item.message.id,
            );
            if (entry.key === "group-author") {
                const authorBox = await rawBox(
                    page,
                    `conversation-message-author-${entry.item.message.id}`,
                );
                const authorStyle = await page
                    .getByTestId(`conversation-message-author-${entry.item.message.id}`)
                    .evaluate((element) => {
                        const style = getComputedStyle(element);
                        return {
                            height: element.getBoundingClientRect().height,
                            whiteSpace: style.whiteSpace,
                            overflow: style.overflow,
                            textOverflow: style.textOverflow,
                            scrollWidth: element.scrollWidth,
                            clientWidth: element.clientWidth,
                        };
                    });
                expect(authorBox.height).toBeLessThan(32);
                expect(authorStyle.height).toBeLessThan(32);
                (measured["group-author"] as Record<string, unknown>).author = {
                    width: Math.round(authorBox.width * 10) / 10,
                    height: Math.round(authorBox.height * 10) / 10,
                    ...authorStyle,
                };
            }
        }
        await page
            .getByTestId(`attachment-image-card-${broken.attachment.id}`)
            .scrollIntoViewIfNeeded();
        await page.waitForTimeout(80);
        await shot(`bubble-error-${size}`);
        const errorTile = await rawBox(page, `attachment-image-error-${broken.attachment.id}`);
        expect(errorTile.height).toBe(120);
        expect(errorTile.width).toBeLessThanOrEqual(240);
        measured.error = {
            width: Math.round(errorTile.width * 10) / 10,
            height: Math.round(errorTile.height * 10) / 10,
        };

        await page
            .getByTestId(`attachment-image-button-${landscape.attachment.id}`)
            .scrollIntoViewIfNeeded();
        await page.waitForTimeout(80);
        const before = await rawBox(
            page,
            `attachment-image-button-${landscape.attachment.id}`,
        );
        await openViewer(page, landscape.attachment.id);
        await shot(`viewer-controls-${size}`);
        const viewerBackground = await page
            .getByTestId("image-viewer")
            .evaluate((element) => getComputedStyle(element).backgroundColor);
        expect(viewerBackground).toBe("rgb(16, 18, 20)");
        const close = await rawBox(page, "image-viewer-close");
        const download = await rawBox(page, "image-viewer-download");
        expect(Math.round(close.width)).toBe(44);
        expect(Math.round(close.height)).toBe(44);
        expect(Math.round(download.width)).toBe(44);
        expect(Math.round(download.height)).toBe(44);
        await expect(page.getByTestId("image-viewer-caption")).toContainText(landscapeName);
        await expect(page.getByTestId("image-viewer-author")).toContainText(groupAuthor.slice(0, 20));
        const center = await viewerCenter(page);
        await page.mouse.dblclick(center.x, center.y);
        await waitForViewerScale(page, 2.5);
        await page.waitForTimeout(120);
        await shot(`viewer-zoomed-${size}`);
        const frame = await rawBox(page, "image-viewer-frame");
        const zoom = await viewerScale(page);
        await page.getByTestId("image-viewer-close").click();
        await expect(page.getByTestId("image-viewer")).toHaveCount(0);
        await page.waitForTimeout(120);
        await shot(`viewer-closed-${size}`);
        const after = await rawBox(
            page,
            `attachment-image-button-${landscape.attachment.id}`,
        );
        expect(Math.abs(after.y - before.y)).toBeLessThanOrEqual(2);
        measured.viewer = {
            background: viewerBackground,
            close: { width: Math.round(close.width), height: Math.round(close.height) },
            download: {
                width: Math.round(download.width),
                height: Math.round(download.height),
            },
            zoom,
            frame: {
                width: Math.round(frame.width * 10) / 10,
                height: Math.round(frame.height * 10) / 10,
            },
            beforeY: Math.round(before.y * 10) / 10,
            afterY: Math.round(after.y * 10) / 10,
        };
        measurements[`${size}-${theme}`] = measured;
    }
    const measurementFile = testInfo.outputPath(`rcm04-measures-${theme}.json`);
    mkdirSync(dirname(measurementFile), { recursive: true });
    writeFileSync(measurementFile, JSON.stringify(measurements, null, 2));
    testInfo.attach("rcm04-measures", {
        body: JSON.stringify(measurements, null, 2),
        contentType: "application/json",
    });
});

test("[CNV-14] compact resting conversation keeps a long name on one line, the whole status and at least 400 px of messages", async ({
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
    const longName = `Very long customer name ${world.suffix}`.padEnd(80, "x").slice(0, 80);
    const contact = world.addContact(longName);
    const text = `CNV-14 compact ${world.suffix}`;
    await world.inbound("w2", contact, { text });
    const conversation = await waitForConversation(world, contact);
    await page.setViewportSize({ width: 320, height: 640 });
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("conversation-header-name")).toHaveText(longName);
    await expect(page.getByText(text)).toBeVisible({ timeout: LOAD_TIMEOUT });
    const name = page.getByTestId("conversation-header-name");
    const nameBox = await name.boundingBox();
    const nameStyle = await name.evaluate((element) => {
        const style = getComputedStyle(element);
        return {
            lineHeight: style.lineHeight,
            overflow: style.overflow,
            textOverflow: style.textOverflow,
            whiteSpace: style.whiteSpace,
        };
    });
    expect(nameBox?.height ?? 0).toBeLessThanOrEqual(20);
    expect(nameStyle.lineHeight).toBe("20px");
    expect(nameStyle.overflow).toBe("hidden");
    expect(nameStyle.textOverflow).toBe("ellipsis");
    expect(nameStyle.whiteSpace).toBe("nowrap");
    const status = page.getByTestId("conversation-header-status");
    await expect(status).toHaveText(t("inbox.statusQueued"));
    const statusBox = await status.boundingBox();
    const metaBox = await page.getByTestId("conversation-header-meta").boundingBox();
    expect((statusBox?.x ?? 0) + (statusBox?.width ?? 0)).toBeLessThanOrEqual(
        (metaBox?.x ?? 0) + (metaBox?.width ?? 0) + 0.5,
    );
    expect(statusBox?.height ?? 0).toBeLessThanOrEqual(18);
    const headerBox = await page.getByTestId("conversation-header").boundingBox();
    expect(headerBox?.height).toBe(56);
    const stripBox = await page.getByTestId("conversation-control-strip").boundingBox();
    expect(stripBox?.height).toBe(36);
    const barBox = await page.getByTestId("conversation-composer").boundingBox();
    expect(barBox?.height).toBe(56);
    const timelineBox = await page.getByTestId("conversation-timeline").boundingBox();
    expect(timelineBox?.height ?? 0).toBeGreaterThanOrEqual(400);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-14-compact-${testInfo.project.name}.png`),
    });
});
