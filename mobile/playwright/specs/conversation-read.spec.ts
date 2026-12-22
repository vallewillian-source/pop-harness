import { deflateSync } from "node:zlib";
import { readFileSync } from "node:fs";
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

function samplePng(): Buffer {
    const width = 96;
    const height = 64;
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
    await expect(page.getByTestId(`attachment-name-${imageAttachment.id}`)).toHaveText(
        "cnv-three.png",
    );
    await expect(page.getByTestId(`attachment-name-${fileAttachment.id}`)).toHaveText(
        "cnv-three.pdf",
    );
    await expect(page.getByTestId(`attachment-image-loading-${imageAttachment.id}`)).toHaveCount(0);

    await page.screenshot({
        path: testInfo.outputPath(`conversation-attachments-${testInfo.project.name}.png`),
    });
    const [fileDownload] = await Promise.all([
        page.waitForEvent("download", { timeout: LOAD_TIMEOUT }),
        page.getByTestId(`attachment-download-${fileAttachment.id}`).click(),
    ]);
    expect(fileDownload.suggestedFilename()).toBe("cnv-three.pdf");
    const [imageDownload] = await Promise.all([
        page.waitForEvent("download", { timeout: LOAD_TIMEOUT }),
        page.getByTestId(`attachment-image-button-${imageAttachment.id}`).click(),
    ]);
    expect(imageDownload.suggestedFilename()).toBe("cnv-three.png");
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
