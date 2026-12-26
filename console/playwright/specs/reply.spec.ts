import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator, Page } from "@playwright/test";
import {
    expect,
    test,
    type E2eHarness,
    type E2eOrg,
    type SinkClient,
    uniquePart,
} from "../fixtures";
import { e2eOutDir } from "../fixtures/bridge";
import { t } from "../fixtures/i18n";
import { test as reactivityTest } from "../fixtures/reactivity";
import { ApiError } from "../harness/api";
import {
    createAgent,
    createDepartment,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { InboxPage } from "../pages/inbox";
import { WhatsappConversationPage } from "../pages/inbox-whatsapp";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const JPG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.jpg"));
const PDF_BYTES = readFileSync(join(ASSETS_DIR, "tiny.pdf"));
const PASSWORD_PDF_BYTES = readFileSync(join(ASSETS_DIR, "password-protected.pdf"));
const THUMB_BASE64 = "/9j/4AAQSkZJRgAB";
const OPERATOR_ACTOR = "user:usr_e2e_operator";
const LONG_QUOTED_TEXT =
    "Good afternoon! I separated the three options you asked for: the blue 1.2 litre coffee maker, the black one with a built-in grinder, and the compact model for two cups. All of them come with a one-year warranty and free delivery in the city centre above R$ 250.";

interface SeededChannel {
    instance: string;
    jid: string;
    contactName: string;
    integrationId: string;
}

interface MessageJson {
    id: string;
    text: string | null;
    attachments?: Array<{
        name?: string | null;
        media_state?: string | null;
        extraction_reason?: string | null;
        kind?: string | null;
    }> | null;
    can_reply?: boolean;
    reply?: {
        message_id?: string | null;
        state?: string;
        kind?: string;
        text?: string | null;
        file_name?: string | null;
        protected?: boolean;
        thumbnail?: { mime?: string; data?: string } | null;
        delivery?: string | null;
    } | null;
}

function projectTheme(testInfo: { project: { name: string } }): "dark" | "light" {
    return testInfo.project.name.endsWith("dark") ? "dark" : "light";
}

function mp4Bytes(): Buffer {
    const ftyp = Buffer.alloc(24);
    ftyp.writeUInt32BE(24, 0);
    ftyp.write("ftyp", 4, "ascii");
    ftyp.write("isom", 8, "ascii");
    ftyp.writeUInt32BE(512, 12);
    ftyp.write("isomiso2", 16, "ascii");
    return ftyp;
}

function mp3Bytes(): Buffer {
    const header = Buffer.from("ID3\x04\x00\x00\x00\x00\x00\x00", "latin1");
    const frame = Buffer.from([0xff, 0xfb, 0x90, 0x00]);
    return Buffer.concat([header, Buffer.alloc(64 * frame.length).map((_, index) => frame[index % 4] ?? 0)]);
}

async function listConversations(org: E2eOrg): Promise<Array<JsonRecord & { id: string }>> {
    const page = await org.api.request<{ items: Array<JsonRecord & { id: string }> }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?limit=200`,
        org.token,
    );
    return page.items;
}

async function listMessages(org: E2eOrg, conversationId: string): Promise<MessageJson[]> {
    const page = await org.api.request<{ items: MessageJson[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages?limit=200`,
        org.token,
    );
    return page.items;
}

async function seedCompanyWhatsAppChannel(
    org: E2eOrg,
    harness: E2eHarness,
    sink: SinkClient,
    label: string,
): Promise<SeededChannel> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Reply ${label} Dept ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [OPERATOR_ACTOR]);
    const instance = `e2e-reply-${label}-${suffix}`;
    const integration = await org.api.request<JsonRecord>(
        "POST",
        `/admin/v1/orgs/${org.id}/integrations`,
        org.token,
        {
            kind: "whatsapp",
            status: "active",
            config_json: {
                evolution_instance_name: instance,
                department_id: department.id,
            },
        },
    );
    const version = typeof integration.version === "number" ? integration.version : 1;
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/integrations/${integration.id}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/json",
                "if-match": String(version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    await expect
        .poll(
            async () => {
                const state = await org.api.request<{ connection_state: string }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/integrations/${integration.id}/whatsapp/state`,
                    org.token,
                );
                return state.connection_state;
            },
            { timeout: 60_000 },
        )
        .toBe("connected");
    const digits = `55${suffix.replace(/\D/g, "").padEnd(9, "7").slice(0, 9)}`;
    return {
        instance,
        jid: `${digits}@s.whatsapp.net`,
        contactName: `Reply Contact ${label} ${suffix}`,
        integrationId: integration.id,
    };
}

async function pollNewConversation(org: E2eOrg, beforeIds: Set<string>): Promise<string> {
    let conversationId = "";
    await expect
        .poll(
            async () => {
                const found = (await listConversations(org)).find((item) => !beforeIds.has(item.id));
                conversationId = found?.id ?? "";
                return found !== undefined;
            },
            { timeout: 60_000 },
        )
        .toBe(true);
    return conversationId;
}

async function openConversationViaText(
    org: E2eOrg,
    sink: SinkClient,
    seeded: SeededChannel,
    marker: string,
    id: string,
): Promise<string> {
    const beforeIds = new Set((await listConversations(org)).map((item) => item.id));
    await sink.inbound.text(seeded.instance, {
        id,
        text: marker,
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    return pollNewConversation(org, beforeIds);
}

function history(page: Page): Locator {
    return page.getByRole("list", { name: t("conversation.historyLabel") });
}

function messageRow(page: Page, text: string): Locator {
    return history(page)
        .locator("li.poph-conv-msg")
        .filter({ has: page.getByText(text, { exact: true }) });
}

function replyQuote(row: Locator): Locator {
    return row.locator(".poph-reply-quote");
}

function banner(page: Page): Locator {
    return page.locator(".poph-reply-banner");
}

function composer(page: Page): Locator {
    return page.getByRole("textbox", { name: t("conversation.composerLabel") });
}

function sendButton(page: Page): Locator {
    return page.locator(".poph-conv-composer__send");
}


async function dismissNotificationsPrompt(page: Page): Promise<void> {
    const prompt = page.locator(".poph-notify-prompt");
    const dismiss = prompt.getByRole("button", { name: t("notifications.promptDismiss") });
    try {
        await dismiss.first().waitFor({ state: "visible", timeout: 3_000 });
        await dismiss.first().click();
    } catch {
        return;
    }
    await expect(prompt).toHaveCount(0);
}

async function openMessageActions(page: Page, row: Locator): Promise<void> {
    await row.scrollIntoViewIfNeeded();
    await row.hover().catch(() => undefined);
    await row.getByRole("button", { name: t("conversation.reply.more") }).click();
    await expect(page.getByRole("menu", { name: t("conversation.reply.more") })).toBeVisible({
        timeout: 15_000,
    });
}

async function chooseReply(page: Page, row: Locator): Promise<void> {
    await openMessageActions(page, row);
    await page.getByRole("menuitem", { name: t("conversation.reply.action") }).click();
    await expect(banner(page)).toBeVisible({ timeout: 15_000 });
}

async function cancelReplyWithButton(page: Page): Promise<void> {
    await banner(page).getByRole("button", { name: t("conversation.reply.cancel") }).click();
    await expect(banner(page)).toBeHidden({ timeout: 15_000 });
}

async function doubleClickOutsideBubble(page: Page, row: Locator): Promise<void> {
    await row.scrollIntoViewIfNeeded();
    const rowBox = await row.boundingBox();
    const cardBox = await row.locator(".poph-conv-msg__card").boundingBox();
    expect(rowBox).not.toBeNull();
    expect(cardBox).not.toBeNull();
    if (rowBox === null || cardBox === null) {
        return;
    }
    const leftSpace = cardBox.x - rowBox.x;
    const rightSpace = rowBox.x + rowBox.width - (cardBox.x + cardBox.width);
    const x = rightSpace >= leftSpace ? rowBox.x + rowBox.width - 8 : rowBox.x + 8;
    const y = rowBox.y + Math.max(4, rowBox.height - 5);
    await page.mouse.dblclick(x, y);
}

async function sendReplyText(page: Page, text: string): Promise<void> {
    await composer(page).fill(text);
    await sendButton(page).click();
}

async function recordWithText(
    sink: SinkClient,
    instance: string,
    kind: "sendText" | "sendMedia",
    marker: string,
): Promise<Record<string, unknown> | undefined> {
    const outbound = await sink.outbound(instance);
    return outbound.find((record) => {
        if (record.kind !== kind) {
            return false;
        }
        if (kind === "sendText") {
            return (record.text ?? "").includes(marker);
        }
        return (record.caption ?? "").includes(marker);
    }) as unknown as Record<string, unknown> | undefined;
}

async function waitForOutboundText(
    sink: SinkClient,
    instance: string,
    marker: string,
): Promise<Record<string, unknown>> {
    let found: Record<string, unknown> | undefined;
    await expect
        .poll(
            async () => {
                found = await recordWithText(sink, instance, "sendText", marker);
                return found !== undefined;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    return found as Record<string, unknown>;
}

async function replyEvent(
    sink: SinkClient,
    instance: string,
    options: {
        id: string;
        jid: string;
        text: string;
        stanzaId: string;
        participant: string;
        quotedMessage: Record<string, unknown>;
        pushName?: string;
        fromMe?: boolean;
        remoteJid?: string;
        remoteJidAlt?: string;
        placement?: "data" | "inner" | "ephemeral" | "documentWithCaption";
        type?: "text" | "image" | "document";
        caption?: string;
        fileName?: string;
        bytes?: Buffer;
        mimetype?: string;
    },
): Promise<void> {
    const reply = {
        stanzaId: options.stanzaId,
        participant: options.participant,
        ...(options.remoteJid !== undefined ? { remoteJid: options.remoteJid } : {}),
        ...(options.remoteJidAlt !== undefined ? { remoteJidAlt: options.remoteJidAlt } : {}),
        quotedMessage: options.quotedMessage,
        ...(options.placement !== undefined ? { placement: options.placement } : {}),
    };
    const base = {
        id: options.id,
        jid: options.jid,
        pushName: options.pushName,
        fromMe: options.fromMe,
        reply,
    };
    if (options.type === "image") {
        await sink.inbound.image(instance, {
            ...base,
            caption: options.caption ?? options.text,
            fileName: options.fileName ?? "reply-image.png",
            mimetype: options.mimetype ?? "image/png",
            bytes: options.bytes ?? JPG_BYTES,
        });
        return;
    }
    if (options.type === "document") {
        await sink.inbound.document(instance, {
            ...base,
            caption: options.caption ?? options.text,
            fileName: options.fileName ?? "reply-document.pdf",
            mimetype: options.mimetype ?? "application/pdf",
            bytes: options.bytes ?? PDF_BYTES,
        });
        return;
    }
    await sink.inbound.text(instance, { ...base, text: options.text });
}

function quoteFieldsOf(record: Record<string, unknown>): Record<string, string> {
    return (record.formFields ?? {}) as Record<string, string>;
}

function assertNestedQuote(
    fields: Record<string, string>,
    expected: { id: string; jid: string; participant: string; key: string; value: string },
): void {
    expect(fields["quoted[key][id]"]).toBe(expected.id);
    expect(fields["quoted[key][remoteJid]"]).toBe(expected.jid);
    expect(fields["quoted[key][participant]"]).toBe(expected.participant);
    expect(fields[expected.key]).toBe(expected.value);
    expect(Object.keys(fields).some((name) => name.toLowerCase().includes("fromme"))).toBe(false);
    expect(fields["quoted"]).toBeUndefined();
}

test("[RPL-16-MATRIX] C1 to C14 quoted blocks plus banner and sent reply in both themes at 390 and 1440 @matrix", async ({
    harness,
    org,
    sink,
    loginAs,
    prefs,
}, testInfo) => {
    mkdirSync(e2eOutDir(), { recursive: true });
    const seeded = await seedCompanyWhatsAppChannel(org, harness, sink, "matrix");
    const conversationId = await openConversationViaText(
        org,
        sink,
        seeded,
        "rpl16 matrix start",
        "rpl16-matrix-start",
    );
    const lockedBefore = (await listMessages(org, conversationId)).length;
    await sink.inbound.document(seeded.instance, {
        id: "rpl16-locked-ext",
        jid: seeded.jid,
        pushName: seeded.contactName,
        fileName: "rpl16-locked-original.pdf",
        mimetype: "application/pdf",
        bytes: PASSWORD_PDF_BYTES,
    });
    await expect
        .poll(
            async () => {
                const items = await listMessages(org, conversationId);
                return items.slice(lockedBefore).some((item) =>
                    (item.attachments ?? []).some(
                        (attachment) =>
                            attachment.name === "rpl16-locked-original.pdf" &&
                            attachment.extraction_reason === "password",
                    ),
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);

    const context = await loginAs("operator");
    await prefs(context, { theme: projectTheme(testInfo) });
    const page = await context.newPage();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.messageText("rpl16 matrix start")).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);

    const name = seeded.contactName;
    const baseQuote = {
        jid: seeded.jid,
        pushName: name,
        participant: seeded.jid,
        type: "text" as const,
    };

    const matrix: Array<{
        rule: string;
        responseText: string;
        stanzaId: string;
        quotedMessage: Record<string, unknown>;
        expectName: string | null;
        expectText: string;
        expectKind: string;
        unavailable?: boolean;
        thumbnail?: "plain" | "sticker" | "none";
        play?: boolean;
        duration?: string;
        clampLines?: number;
        lock?: boolean;
        type?: "text" | "image" | "document";
        placement?: "data" | "inner" | "ephemeral" | "documentWithCaption";
        caption?: string;
        fileName?: string;
        bytes?: Buffer;
        mimetype?: string;
        jumpAllowed?: boolean;
    }> = [
        {
            rule: "C1",
            responseText: "rpl16 c01 response",
            stanzaId: "rpl16-c01-orig",
            quotedMessage: { conversation: "Tem em azul?" },
            expectName: name,
            expectText: "Tem em azul?",
            expectKind: "text",
        },
        {
            rule: "C2",
            responseText: "rpl16 c02 response",
            stanzaId: "rpl16-c02-orig",
            quotedMessage: { conversation: LONG_QUOTED_TEXT },
            expectName: name,
            expectText: LONG_QUOTED_TEXT,
            expectKind: "text",
            clampLines: 3,
        },
        {
            rule: "C3",
            responseText: "rpl16 c03 caption response",
            stanzaId: "rpl16-c03-orig",
            quotedMessage: {
                imageMessage: {
                    mimetype: "image/jpeg",
                    caption: "Is this it?",
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: name,
            expectText: "Is this it?",
            expectKind: "image",
            thumbnail: "plain",
        },
        {
            rule: "C3",
            responseText: "rpl16 c03 no caption response",
            stanzaId: "rpl16-c03b-orig",
            quotedMessage: {
                imageMessage: { mimetype: "image/jpeg", jpegThumbnail: THUMB_BASE64 },
            },
            expectName: name,
            expectText: t("conversation.media.kind.image"),
            expectKind: "image",
            thumbnail: "plain",
        },
        {
            rule: "C4",
            responseText: "rpl16 c04 response",
            stanzaId: "rpl16-c04-orig",
            quotedMessage: {
                videoMessage: {
                    mimetype: "video/mp4",
                    caption: "Demonstration",
                    seconds: 18,
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: name,
            expectText: "Demonstration",
            expectKind: "video",
            thumbnail: "plain",
            play: true,
            duration: "0:18",
            type: "image",
            placement: "inner",
            caption: "rpl16 c04 response",
        },
        {
            rule: "C5",
            responseText: "rpl16 c05 response",
            stanzaId: "rpl16-c05-orig",
            quotedMessage: {
                videoMessage: {
                    mimetype: "video/mp4",
                    gifPlayback: true,
                    seconds: 2,
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: name,
            expectText: t("conversation.reply.gif"),
            expectKind: "gif",
            thumbnail: "plain",
        },
        {
            rule: "C6",
            responseText: "rpl16 c06 response",
            stanzaId: "rpl16-c06-orig",
            quotedMessage: {
                stickerMessage: { mimetype: "image/webp", jpegThumbnail: THUMB_BASE64 },
            },
            expectName: name,
            expectText: t("conversation.media.kind.sticker"),
            expectKind: "sticker",
            thumbnail: "sticker",
        },
        {
            rule: "C7",
            responseText: "rpl16 c07 response",
            stanzaId: "rpl16-c07-orig",
            quotedMessage: {
                audioMessage: { mimetype: "audio/ogg; codecs=opus", ptt: true, seconds: 32 },
            },
            expectName: name,
            expectText: t("conversation.media.badge.voice"),
            expectKind: "voice",
            thumbnail: "none",
            duration: "0:32",
        },
        {
            rule: "C8",
            responseText: "rpl16 c08 response",
            stanzaId: "rpl16-c08-orig",
            quotedMessage: {
                audioMessage: { mimetype: "audio/mpeg", ptt: false, seconds: 185 },
            },
            expectName: name,
            expectText: t("conversation.media.kind.audio"),
            expectKind: "audio",
            thumbnail: "none",
            duration: "3:05",
        },
        {
            rule: "C9",
            responseText: "rpl16 c09 response",
            stanzaId: "rpl16-c09-orig",
            quotedMessage: {
                documentMessage: {
                    mimetype: "application/pdf",
                    fileName: "tabela-de-precos.pdf",
                },
            },
            expectName: name,
            expectText: "tabela-de-precos.pdf",
            expectKind: "document",
            thumbnail: "none",
            type: "document",
            placement: "documentWithCaption",
            fileName: "rpl16-reply-doc.pdf",
            caption: "rpl16 c09 response",
        },
        {
            rule: "C10",
            responseText: "rpl16 c10 response",
            stanzaId: "rpl16-locked-ext",
            quotedMessage: {
                documentMessage: {
                    mimetype: "application/pdf",
                    fileName: "rpl16-locked-original.pdf",
                },
            },
            expectName: name,
            expectText: "rpl16-locked-original.pdf",
            expectKind: "document",
            thumbnail: "none",
            lock: true,
        },
        {
            rule: "C11",
            responseText: "rpl16 c11 location response",
            stanzaId: "rpl16-c11-location-orig",
            quotedMessage: { locationMessage: { degreesLatitude: -22.9 } },
            expectName: name,
            expectText: t("conversation.reply.location"),
            expectKind: "location",
            thumbnail: "none",
        },
        {
            rule: "C11",
            responseText: "rpl16 c11 contact response",
            stanzaId: "rpl16-c11-contact-orig",
            quotedMessage: { contactMessage: { displayName: "Rpl Contact Card" } },
            expectName: name,
            expectText: t("conversation.reply.contact"),
            expectKind: "contact",
            thumbnail: "none",
        },
        {
            rule: "C11",
            responseText: "rpl16 c11 poll response",
            stanzaId: "rpl16-c11-poll-orig",
            quotedMessage: { pollCreationMessage: { name: "Rpl Poll" } },
            expectName: name,
            expectText: t("conversation.reply.poll"),
            expectKind: "poll",
            thumbnail: "none",
        },
        {
            rule: "C11",
            responseText: "rpl16 c11 other response",
            stanzaId: "rpl16-c11-other-orig",
            quotedMessage: { unusualMessage: { value: 1 } },
            expectName: name,
            expectText: t("conversation.reply.unsupported"),
            expectKind: "other",
            thumbnail: "none",
        },
        {
            rule: "C12",
            responseText: "rpl16 c12 response",
            stanzaId: "rpl16-c12-missing-orig",
            quotedMessage: {
                imageMessage: {
                    mimetype: "image/jpeg",
                    caption: "Stored summary",
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: name,
            expectText: "Stored summary",
            expectKind: "image",
            thumbnail: "plain",
            jumpAllowed: true,
        },
        {
            rule: "C13",
            responseText: "rpl16 c13 response",
            stanzaId: "rpl16-c13-unavailable-orig",
            quotedMessage: { extendedTextMessage: { text: "" } },
            expectName: null,
            expectText: t("conversation.reply.unavailable"),
            expectKind: "text",
            unavailable: true,
            thumbnail: "none",
        },
        {
            rule: "C14",
            responseText: "rpl16 c14 response",
            stanzaId: "rpl16-c14-orig",
            quotedMessage: {
                extendedTextMessage: {
                    text: "Yes, until Friday.",
                    contextInfo: {
                        stanzaId: "rpl16-inner",
                        participant: seeded.jid,
                        quotedMessage: { conversation: "Inner must not render" },
                    },
                },
            },
            expectName: name,
            expectText: "Yes, until Friday.",
            expectKind: "text",
            thumbnail: "none",
            placement: "ephemeral",
        },
    ];

    for (const [index, item] of matrix.entries()) {
        await replyEvent(sink, seeded.instance, {
            ...baseQuote,
            id: `rpl16-matrix-reply-${index}`,
            text: item.responseText,
            stanzaId: item.stanzaId,
            quotedMessage: item.quotedMessage,
            placement: item.placement,
            type: item.type ?? "text",
            caption: item.caption,
            fileName: item.fileName,
            bytes: item.bytes,
            mimetype: item.mimetype,
        });
        const row = messageRow(page, item.responseText);
        await expect(row).toBeVisible({ timeout: 30_000 });
        const quote = replyQuote(row);
        await expect(quote).toBeVisible();
        await expect(quote).toHaveAttribute("data-kind", item.expectKind);
        if (item.unavailable === true) {
            await expect(quote).toHaveClass(/poph-reply-quote--unavailable/);
            await expect(quote.locator(".poph-reply-quote__name")).toHaveCount(0);
            const style = await quote.locator(".poph-reply-quote__line").evaluate((element) => {
                const computed = window.getComputedStyle(element);
                return { fontStyle: computed.fontStyle, text: element.textContent ?? "" };
            });
            expect(style.fontStyle).toBe("italic");
            expect(style.text).toContain(item.expectText);
        } else {
            await expect(quote).toHaveAttribute("data-author-token", "--poph-reply-contact-ink");
            await expect(quote.locator(".poph-reply-quote__name")).toHaveText(item.expectName ?? "");
            await expect(quote.locator(".poph-reply-quote__line")).toContainText(item.expectText);
        }
        if (item.rule === "C12") {
            await expect(quote).toHaveAttribute("data-author-token", "--poph-reply-contact-ink");
        }
        if (item.thumbnail === "plain") {
            await expect(quote.locator(".poph-reply-quote__thumb")).toBeVisible();
            await expect(quote.locator(".poph-reply-quote__thumb--sticker")).toHaveCount(0);
        }
        if (item.thumbnail === "sticker") {
            await expect(quote.locator(".poph-reply-quote__thumb--sticker")).toBeVisible();
        }
        if (item.thumbnail === "none") {
            await expect(quote.locator(".poph-reply-quote__thumb")).toHaveCount(0);
        }
        if (item.play === true) {
            await expect(quote.locator(".poph-reply-quote__play")).toBeVisible();
        }
        if (item.rule === "C5") {
            await expect(quote.locator(".poph-reply-quote__play")).toHaveCount(0);
        }
        if (item.duration !== undefined) {
            await expect(quote.locator(".poph-reply-quote__duration")).toContainText(item.duration);
        }
        if (item.clampLines !== undefined) {
            const clamped = await quote.locator(".poph-reply-quote__line").evaluate((element) => {
                const computed = window.getComputedStyle(element);
                return {
                    lineClamp: computed.webkitLineClamp || computed.getPropertyValue("-webkit-line-clamp"),
                    clientHeight: element.clientHeight,
                    scrollHeight: element.scrollHeight,
                    lines: element.getAttribute("style") ?? "",
                };
            });
            expect(clamped.lines).toContain(`--poph-reply-lines: ${item.clampLines}`);
            expect(clamped.lineClamp).toBe(String(item.clampLines));
            expect(clamped.scrollHeight).toBeGreaterThanOrEqual(clamped.clientHeight);
            expect(clamped.clientHeight).toBeLessThanOrEqual(item.clampLines * 18 + 4);
        }
        if (item.lock === true) {
            const icon = await quote.locator(".poph-reply-quote__icon").innerHTML();
            expect(icon).toContain("M8 11V7a4 4 0 0 1 8 0v4");
        }
        if (item.rule === "C14") {
            await expect(quote).not.toContainText("Inner must not render");
        }
        if (item.rule === "C12") {
            const apiItems = await listMessages(org, conversationId);
            const stored = apiItems.find((entry) => entry.text === item.responseText);
            expect(stored?.reply?.state).toBe("missing");
            expect(stored?.reply?.message_id).toBeNull();
        }
        const shot = join(
            e2eOutDir(),
            `rpl16-matrix-${testInfo.project.name}-${item.rule.toLowerCase()}-${index}.png`,
        );
        await testInfo.attach(`matrix-${item.rule}-${index}`, {
            body: await quote.screenshot({ path: shot }),
            contentType: "image/png",
        });
    }

    const startRow = messageRow(page, "rpl16 matrix start").first();
    await chooseReply(page, startRow);
    await expect(banner(page)).toHaveAttribute(
        "aria-label",
        t("conversation.reply.replyingTo", { name }),
    );
    await expect(replyQuote(banner(page))).toContainText("rpl16 matrix start");
    await expect(composer(page)).toBeFocused();
    await expect(page.locator(".poph-conv-composer__hint")).toHaveText(
        t("conversation.reply.hint"),
    );
    await testInfo.attach("matrix-banner", {
        body: await banner(page).screenshot({
            path: join(e2eOutDir(), `rpl16-matrix-${testInfo.project.name}-banner.png`),
        }),
        contentType: "image/png",
    });
    await sendReplyText(page, "rpl16 matrix answer");
    const answerRow = messageRow(page, "rpl16 matrix answer");
    await expect(answerRow).toBeVisible({ timeout: 30_000 });
    await expect(replyQuote(answerRow)).toContainText("rpl16 matrix start");
    await testInfo.attach("matrix-sent-reply", {
        body: await answerRow.screenshot({
            path: join(e2eOutDir(), `rpl16-matrix-${testInfo.project.name}-sent-reply.png`),
        }),
        contentType: "image/png",
    });
    await replyQuote(answerRow).click();
    await expect(startRow).toHaveClass(/poph-conv-msg--jump/, { timeout: 15_000 });
});

test("[RPL-16-SEND] outgoing text, media and emoji replies reach the simulator with valid quotes including retry @matrix", async ({
    harness,
    org,
    sink,
    loginAs,
    prefs,
}, testInfo) => {
    const seeded = await seedCompanyWhatsAppChannel(org, harness, sink, "send");
    const conversationId = await openConversationViaText(
        org,
        sink,
        seeded,
        "rpl16 send original",
        "rpl16-send-orig",
    );
    await sink.inbound.text(seeded.instance, {
        id: "rpl16-send-second",
        text: "rpl16 send second",
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    await sink.inbound.sticker(seeded.instance, {
        id: "rpl16-sticker-orig",
        jid: seeded.jid,
        pushName: seeded.contactName,
        mimetype: "image/webp",
        fileName: "sticker.webp",
        bytes: readFileSync(join(ASSETS_DIR, "tiny.webp")),
    });
    const context = await loginAs("operator");
    await prefs(context, { theme: projectTheme(testInfo) });
    const page = await context.newPage();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.messageText("rpl16 send original")).toBeVisible({
        timeout: 30_000,
    });
    await expect(conversation.messageText("rpl16 send second")).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    const originalRow = messageRow(page, "rpl16 send original").first();
    const eta = { id: "rpl16-send-orig", jid: seeded.jid, participant: seeded.jid };

    await chooseReply(page, originalRow);
    await sendReplyText(page, "rpl16 r1 text reply");
    const r1Row = messageRow(page, "rpl16 r1 text reply");
    await expect(r1Row).toBeVisible({ timeout: 30_000 });
    await expect(replyQuote(r1Row)).toContainText("rpl16 send original");
    const r1 = await waitForOutboundText(sink, seeded.instance, "rpl16 r1 text reply");
    expect(r1.quoteApplied).toBe(true);
    const r1Quoted = r1.quoted as Record<string, unknown>;
    expect((r1Quoted.key as Record<string, unknown>).id).toBe(eta.id);
    expect((r1Quoted.key as Record<string, unknown>).remoteJid).toBe(eta.jid);
    expect((r1Quoted.key as Record<string, unknown>).participant).toBe(eta.participant);
    expect("fromMe" in (r1Quoted.key as Record<string, unknown>)).toBe(false);
    expect("fromMe" in r1Quoted).toBe(false);
    expect((r1Quoted.message as Record<string, unknown>).conversation).toBe("rpl16 send original");

    await chooseReply(page, originalRow);
    await composer(page).fill("rpl16 photo caption");
    await page.locator('input[type="file"]').setInputFiles({
        name: "rpl16-photo.jpg",
        mimeType: "image/jpeg",
        buffer: JPG_BYTES,
    });
    await expect(conversation.queueGroup().getByText("rpl16-photo.jpg")).toBeVisible({
        timeout: 15_000,
    });
    await sendButton(page).click();
    await expect(conversation.messageText("rpl16-photo.jpg")).toBeVisible({ timeout: 30_000 });
    const photoRecord = await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.find(
                    (record) => record.kind === "sendMedia" && record.fileName === "rpl16-photo.jpg",
                );
            },
            { timeout: 30_000 },
        )
        .toBeTruthy()
        .then(async () => {
            const records = await sink.outbound(seeded.instance);
            return records.find(
                (record) => record.kind === "sendMedia" && record.fileName === "rpl16-photo.jpg",
            ) as unknown as Record<string, unknown>;
        });
    expect(photoRecord.quoteApplied).toBe(true);
    assertNestedQuote(quoteFieldsOf(photoRecord), {
        ...eta,
        key: "quoted[message][conversation]",
        value: "rpl16 send original",
    });
    const photoRow = messageRow(page, "rpl16-photo.jpg");
    await expect(replyQuote(photoRow)).toContainText("rpl16 send original");

    await chooseReply(page, originalRow);
    await composer(page).fill("rpl16 video caption");
    await page.locator('input[type="file"]').setInputFiles({
        name: "rpl16-video.mp4",
        mimeType: "video/mp4",
        buffer: mp4Bytes(),
    });
    await expect(conversation.queueGroup().getByText("rpl16-video.mp4")).toBeVisible({
        timeout: 15_000,
    });
    await sendButton(page).click();
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.some(
                    (record) => record.kind === "sendMedia" && record.fileName === "rpl16-video.mp4",
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const videoRecord = (await sink.outbound(seeded.instance)).find(
        (record) => record.kind === "sendMedia" && record.fileName === "rpl16-video.mp4",
    ) as unknown as Record<string, unknown>;
    expect(videoRecord.quoteApplied).toBe(true);
    assertNestedQuote(quoteFieldsOf(videoRecord), {
        ...eta,
        key: "quoted[message][conversation]",
        value: "rpl16 send original",
    });

    await chooseReply(page, originalRow);
    await composer(page).fill("rpl16 audio caption");
    await page.locator('input[type="file"]').setInputFiles({
        name: "rpl16-audio.mp3",
        mimeType: "audio/mpeg",
        buffer: mp3Bytes(),
    });
    await expect(conversation.queueGroup().getByText("rpl16-audio.mp3")).toBeVisible({
        timeout: 15_000,
    });
    await sendButton(page).click();
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.some(
                    (record) => record.kind === "sendMedia" && record.fileName === "rpl16-audio.mp3",
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const audioRecord = (await sink.outbound(seeded.instance)).find(
        (record) => record.kind === "sendMedia" && record.fileName === "rpl16-audio.mp3",
    ) as unknown as Record<string, unknown>;
    expect(audioRecord.quoteApplied).toBe(true);
    assertNestedQuote(quoteFieldsOf(audioRecord), {
        ...eta,
        key: "quoted[message][conversation]",
        value: "rpl16 send original",
    });

    await chooseReply(page, originalRow);
    await composer(page).fill("rpl16 document caption");
    await page.locator('input[type="file"]').setInputFiles({
        name: "rpl16-document.pdf",
        mimeType: "application/pdf",
        buffer: PDF_BYTES,
    });
    await expect(conversation.queueGroup().getByText("rpl16-document.pdf")).toBeVisible({
        timeout: 15_000,
    });
    await sendButton(page).click();
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.some(
                    (record) =>
                        record.kind === "sendMedia" && record.fileName === "rpl16-document.pdf",
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const documentRecord = (await sink.outbound(seeded.instance)).find(
        (record) => record.kind === "sendMedia" && record.fileName === "rpl16-document.pdf",
    ) as unknown as Record<string, unknown>;
    expect(documentRecord.quoteApplied).toBe(true);
    assertNestedQuote(quoteFieldsOf(documentRecord), {
        ...eta,
        key: "quoted[message][conversation]",
        value: "rpl16 send original",
    });
    const documentRow = messageRow(page, "rpl16-document.pdf");
    await expect(replyQuote(documentRow)).toContainText("rpl16 send original");

    await chooseReply(page, originalRow);
    await sendReplyText(page, "👍");
    const emojiRow = messageRow(page, "👍").first();
    await expect(emojiRow).toBeVisible({ timeout: 30_000 });
    await expect(replyQuote(emojiRow)).toContainText("rpl16 send original");
    const emojiRecord = await waitForOutboundText(sink, seeded.instance, "👍");
    expect(emojiRecord.quoteApplied).toBe(true);

    const stickerRow = history(page).locator("li.poph-conv-msg").filter({
        has: page.locator(".poph-conv-msg__sticker"),
    }).first();
    await expect(stickerRow).toBeVisible({ timeout: 30_000 });
    await chooseReply(page, stickerRow);
    await sendReplyText(page, "rpl16 reply to sticker");
    const stickerReplyRow = messageRow(page, "rpl16 reply to sticker");
    await expect(stickerReplyRow).toBeVisible({ timeout: 30_000 });
    await expect(replyQuote(stickerReplyRow)).toContainText(
        t("conversation.media.kind.sticker"),
    );
    const stickerQuoteRecord = await waitForOutboundText(
        sink,
        seeded.instance,
        "rpl16 reply to sticker",
    );
    expect(stickerQuoteRecord.quoteApplied).toBe(true);
    const stickerMessage = (
        (stickerQuoteRecord.quoted as Record<string, unknown>).message as Record<string, unknown>
    ).stickerMessage;
    expect(stickerMessage).toBeDefined();

    await sink.failSend(seeded.instance, {
        kind: "sendText",
        status: 500,
        textIncludes: "rpl16 retry answer",
        times: 1,
    });
    await chooseReply(page, originalRow);
    await sendReplyText(page, "rpl16 retry answer");
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.some(
                    (record) =>
                        record.kind === "sendText" &&
                        (record.text ?? "").includes("rpl16 retry answer") &&
                        record.quoteApplied === true,
                );
            },
            { timeout: 45_000 },
        )
        .toBe(true);
    const rejected = await sink.rejected(seeded.instance);
    expect(
        rejected.some(
            (record) =>
                (record.text ?? "").includes("rpl16 retry answer") && record.status === 500,
        ),
    ).toBe(true);
    const retryRecord = await waitForOutboundText(sink, seeded.instance, "rpl16 retry answer");
    expect(retryRecord.quoteApplied).toBe(true);
    expect(
        ((retryRecord.quoted as Record<string, unknown>).key as Record<string, unknown>).id,
    ).toBe("rpl16-send-orig");

    await chooseReply(page, originalRow);
    await composer(page).fill("rpl16 two files");
    await page.locator('input[type="file"]').setInputFiles([
        { name: "rpl16-first.jpg", mimeType: "image/jpeg", buffer: JPG_BYTES },
        { name: "rpl16-second.pdf", mimeType: "application/pdf", buffer: PDF_BYTES },
    ]);
    await expect(conversation.queueGroup().getByText("rpl16-first.jpg")).toBeVisible({
        timeout: 15_000,
    });
    await sendButton(page).click();
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return (
                    records.some(
                        (record) =>
                            record.kind === "sendMedia" &&
                            record.fileName === "rpl16-first.jpg",
                    ) &&
                    records.some(
                        (record) =>
                            record.kind === "sendMedia" &&
                            record.fileName === "rpl16-second.pdf",
                    )
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const multiRecords = await sink.outbound(seeded.instance);
    const firstFile = multiRecords.find(
        (record) => record.kind === "sendMedia" && record.fileName === "rpl16-first.jpg",
    ) as unknown as Record<string, unknown>;
    const secondFile = multiRecords.find(
        (record) => record.kind === "sendMedia" && record.fileName === "rpl16-second.pdf",
    ) as unknown as Record<string, unknown>;
    expect(firstFile.quoteApplied).toBe(true);
    assertNestedQuote(quoteFieldsOf(firstFile), {
        ...eta,
        key: "quoted[message][conversation]",
        value: "rpl16 send original",
    });
    expect(secondFile.quoteApplied).toBe(false);
    expect(quoteFieldsOf(secondFile)["quoted[key][id]"]).toBeUndefined();
    const firstRow = messageRow(page, "rpl16-first.jpg");
    const secondRow = messageRow(page, "rpl16-second.pdf");
    await expect(replyQuote(firstRow)).toContainText("rpl16 send original");
    await expect(replyQuote(secondRow)).toHaveCount(0);
});

test("[RPL-16-ACTIONS] menu, Esc, Alt+R, double click, drafts, jump and late link work in the Console @matrix", async ({
    harness,
    org,
    sink,
    loginAs,
    prefs,
}, testInfo) => {
    const seeded = await seedCompanyWhatsAppChannel(org, harness, sink, "actions");
    const conversationId = await openConversationViaText(
        org,
        sink,
        seeded,
        "rpl16 target one",
        "rpl16-target-one-ext",
    );
    await sink.inbound.text(seeded.instance, {
        id: "rpl16-target-two-ext",
        text: "rpl16 target two",
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    await sink.inbound.text(seeded.instance, {
        id: "rpl16-late-two-ext",
        text: "rpl16 another contact",
        jid: `${"55"}11999999901@s.whatsapp.net`,
        pushName: "Second Reply Contact",
    });
    await expect
        .poll(async () => (await listConversations(org)).length, { timeout: 30_000 })
        .toBeGreaterThanOrEqual(2);
    const context = await loginAs("operator");
    await prefs(context, { theme: projectTheme(testInfo) });
    const page = await context.newPage();
    const inbox = new InboxPage(page, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    await inbox.conversationLink(seeded.contactName).click();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await expect(conversation.messageText("rpl16 target two")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.messageText("rpl16 target one")).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);

    const oneRow = messageRow(page, "rpl16 target one").first();
    const twoRow = messageRow(page, "rpl16 target two").first();

    await chooseReply(page, twoRow);
    await expect(replyQuote(banner(page))).toContainText("rpl16 target two");
    await expect(composer(page)).toBeFocused();
    await composer(page).fill("rpl16 esc draft");
    await page.keyboard.press("Escape");
    await expect(banner(page)).toBeHidden({ timeout: 15_000 });
    await expect(composer(page)).toHaveValue("rpl16 esc draft");
    await expect(composer(page)).toBeFocused();

    await composer(page).fill("");
    await composer(page).focus();
    await page.keyboard.press("Alt+r");
    await expect(banner(page)).toBeVisible({ timeout: 15_000 });
    await expect(replyQuote(banner(page))).toContainText("rpl16 target two");
    await cancelReplyWithButton(page);

    await oneRow.evaluate((element) => (element as HTMLElement).focus());
    await page.keyboard.press("Alt+r");
    await expect(banner(page)).toBeVisible({ timeout: 15_000 });
    await expect(replyQuote(banner(page))).toContainText("rpl16 target one");
    await page.keyboard.press("Escape");
    await expect(banner(page)).toBeHidden({ timeout: 15_000 });

    await doubleClickOutsideBubble(page, twoRow);
    await expect(banner(page)).toBeVisible({ timeout: 15_000 });
    await expect(replyQuote(banner(page))).toContainText("rpl16 target two");
    await page.keyboard.press("Escape");
    await expect(banner(page)).toBeHidden({ timeout: 15_000 });

    await replyEvent(sink, seeded.instance, {
        id: "rpl16-linked-reply",
        jid: seeded.jid,
        pushName: seeded.contactName,
        text: "rpl16 linked reply",
        stanzaId: "rpl16-target-one-ext",
        participant: seeded.jid,
        quotedMessage: { conversation: "rpl16 target one" },
    });
    const linkedRow = messageRow(page, "rpl16 linked reply");
    await expect(linkedRow).toBeVisible({ timeout: 30_000 });
    await replyQuote(linkedRow).click();
    await expect(oneRow).toHaveClass(/poph-conv-msg--jump/, { timeout: 15_000 });

    await replyEvent(sink, seeded.instance, {
        id: "rpl16-missing-reply",
        jid: seeded.jid,
        pushName: seeded.contactName,
        text: "rpl16 missing reply",
        stanzaId: "rpl16-does-not-exist",
        participant: seeded.jid,
        quotedMessage: { conversation: "Missing original text" },
    });
    const missingRow = messageRow(page, "rpl16 missing reply");
    await expect(missingRow).toBeVisible({ timeout: 30_000 });
    await replyQuote(missingRow).click();
    await expect(page.locator(".poph-reply-notice")).toHaveText(
        t("conversation.reply.missing"),
        { timeout: 15_000 },
    );

    await replyEvent(sink, seeded.instance, {
        id: "rpl16-late-reply",
        jid: seeded.jid,
        pushName: seeded.contactName,
        text: "rpl16 late reply message",
        stanzaId: "rpl16-late-orig",
        participant: seeded.jid,
        quotedMessage: { conversation: "rpl16 late original text" },
    });
    const lateRow = messageRow(page, "rpl16 late reply message");
    await expect(lateRow).toBeVisible({ timeout: 30_000 });
    const lateQuoteBefore = replyQuote(lateRow);
    const beforeBox = await lateQuoteBefore.boundingBox();
    await replyQuote(lateRow).click();
    await expect(page.locator(".poph-reply-notice")).toHaveText(
        t("conversation.reply.missing"),
        { timeout: 15_000 },
    );
    await sink.inbound.text(seeded.instance, {
        id: "rpl16-late-orig",
        text: "rpl16 late original text",
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    let lateOriginalId = "";
    await expect
        .poll(
            async () => {
                const items = await listMessages(org, conversationId);
                const stored = items.find((item) => item.text === "rpl16 late reply message");
                lateOriginalId = stored?.reply?.message_id ?? "";
                return lateOriginalId;
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const lateOriginalById = history(page).locator(
        `li.poph-conv-msg[data-message-id="${lateOriginalId}"]`,
    );
    await expect(lateOriginalById).toBeVisible({ timeout: 30_000 });
    const afterBox = await replyQuote(lateRow).boundingBox();
    expect(beforeBox).not.toBeNull();
    expect(afterBox).not.toBeNull();
    if (beforeBox !== null && afterBox !== null) {
        expect(Math.abs(afterBox.height - beforeBox.height)).toBeLessThanOrEqual(1);
    }
    await expect
        .poll(
            async () => {
                await replyQuote(lateRow).click();
                return lateOriginalById.evaluate((element) =>
                    element.classList.contains("poph-conv-msg--jump"),
                );
            },
            { timeout: 15_000 },
        )
        .toBe(true);

    await chooseReply(page, oneRow);
    await composer(page).fill("rpl16 draft kept");
    await page.goBack();
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    await inbox.conversationLink("Second Reply Contact").click();
    await expect(page.getByRole("heading", { name: "Second Reply Contact" })).toBeVisible({
        timeout: 30_000,
    });
    await expect(banner(page)).toBeHidden();
    await expect(composer(page)).toHaveValue("");
    await page.goBack();
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    await inbox.conversationLink(seeded.contactName).click();
    await expect(page.getByRole("heading", { name: seeded.contactName })).toBeVisible({
        timeout: 30_000,
    });
    await expect(composer(page)).toHaveValue("rpl16 draft kept");
    await expect(replyQuote(banner(page))).toContainText("rpl16 target one");
    await sendButton(page).click();
    const sentRow = messageRow(page, "rpl16 draft kept");
    await expect(sentRow).toBeVisible({ timeout: 30_000 });
    await expect(replyQuote(sentRow)).toContainText("rpl16 target one");
    await expect(banner(page)).toBeHidden({ timeout: 15_000 });
    await expect(composer(page)).toHaveValue("");
});

test("[RPL-16-REPEAT] repeated client key does not duplicate and another quoted target conflicts @matrix", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const seeded = await seedCompanyWhatsAppChannel(org, harness, sink, "repeat");
    const conversationId = await openConversationViaText(
        org,
        sink,
        seeded,
        "rpl16 repeat target one",
        "rpl16-repeat-one",
    );
    await sink.inbound.text(seeded.instance, {
        id: "rpl16-repeat-two",
        text: "rpl16 repeat target two",
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    let targetOne = "";
    let targetTwo = "";
    await expect
        .poll(
            async () => {
                const items = await listMessages(org, conversationId);
                targetOne = items.find((item) => item.text === "rpl16 repeat target one")?.id ?? "";
                targetTwo = items.find((item) => item.text === "rpl16 repeat target two")?.id ?? "";
                return targetOne !== "" && targetTwo !== "";
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const body = {
        text: "rpl16 repeated answer",
        client_message_id: `rpl16-repeat-${uniquePart()}`,
        reply_to_message_id: targetOne,
    };
    const first = await org.api.request<{ repeated?: boolean; message: { id: string } }>(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages`,
        org.token,
        body,
    );
    expect(first.repeated).toBe(false);
    const second = await org.api.request<{ repeated?: boolean; message: { id: string } }>(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages`,
        org.token,
        body,
    );
    expect(second.repeated).toBe(true);
    expect(second.message.id).toBe(first.message.id);
    let conflictStatus = 0;
    let conflictCode = "";
    try {
        await org.api.request(
            "POST",
            `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages`,
            org.token,
            { ...body, reply_to_message_id: targetTwo },
        );
    } catch (error) {
        if (error instanceof ApiError) {
            conflictStatus = error.status;
            conflictCode = error.code;
        }
    }
    expect(conflictStatus).toBe(409);
    expect(conflictCode).toBe("idempotency_conflict");
    const items = await listMessages(org, conversationId);
    expect(items.filter((item) => item.text === "rpl16 repeated answer")).toHaveLength(1);
    const context = await loginAs("operator");
    const page = await context.newPage();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await dismissNotificationsPrompt(page);
    await expectedRepeatedCount(page, 1);
});

async function expectedRepeatedCount(page: Page, count: number): Promise<void> {
    await expect(messageRow(page, "rpl16 repeated answer")).toHaveCount(count, {
        timeout: 30_000,
    });
}

test("[RPL-16-FAILED] failed quoted target sends without a quote and shows the E3 notice @matrix", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const seeded = await seedCompanyWhatsAppChannel(org, harness, sink, "failed");
    const conversationId = await openConversationViaText(
        org,
        sink,
        seeded,
        "rpl16 failed seed",
        "rpl16-failed-seed",
    );
    await combSinkClean(sink, seeded.instance);
    await sink.failSend(seeded.instance, {
        kind: "sendText",
        status: 400,
        textIncludes: "rpl16 failed original",
        delayMs: 800,
    });
    const original = await org.api.request<{ message: { id: string } }>(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages`,
        org.token,
        { text: "rpl16 failed original", client_message_id: `rpl16-failed-orig-${uniquePart()}` },
    );
    const answer = await org.api.request<{ message: { id: string } }>(
        "POST",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages`,
        org.token,
        {
            text: "rpl16 failed answer",
            client_message_id: `rpl16-failed-reply-${uniquePart()}`,
            reply_to_message_id: original.message.id,
        },
    );
    await expect
        .poll(
            async () => {
                const rejected = await sink.rejected(seeded.instance);
                return rejected.some(
                    (record) =>
                        (record.text ?? "").includes("rpl16 failed original") &&
                        record.status === 400,
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(seeded.instance);
                return records.some(
                    (record) =>
                        record.kind === "sendText" &&
                        (record.text ?? "").includes("rpl16 failed answer") &&
                        record.quoteApplied === false,
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const answerRecord = await waitForOutboundText(sink, seeded.instance, "rpl16 failed answer");
    expect(answerRecord.quoteApplied).toBe(false);
    expect("quoted" in (answerRecord.body as Record<string, unknown>)).toBe(false);
    await expect
        .poll(
            async () => {
                const items = await listMessages(org, conversationId);
                return items.find((item) => item.id === answer.message.id)?.reply?.delivery ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("skipped");
    const context = await loginAs("operator");
    const page = await context.newPage();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    const row = messageRow(page, "rpl16 failed answer");
    await expect(row).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    await expect(replyQuote(row)).toContainText("rpl16 failed original");
    await expect(row.getByText(t("conversation.reply.notDelivered"))).toBeVisible({
        timeout: 30_000,
    });
});

async function combSinkClean(sink: SinkClient, instance: string): Promise<void> {
    await sink.clearFailures(instance);
}

test("[RPL-16-UNSUPPORTED] channel without reply capability shows no reply action @matrix", async ({
    harness,
    org,
    loginAs,
}) => {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Reply Site Dept ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [OPERATOR_ACTOR]);
    const agent = await createAgent(org.api, org.token, org.id, {
        name: `Reply Site Agent ${suffix}`,
        slug: `e2e-reply-site-${suffix}`,
        departmentId: department.id,
    });
    const created = await org.api.request<{ conversation_id: string }>(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/site-conversations`,
        org.token,
        { external_ref: `rpl16-site-${suffix}` },
    );
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/site-conversations/${created.conversation_id}/messages`,
        org.token,
        { text: "rpl16 site message", idempotency_key: `rpl16-site-msg-${suffix}` },
    );
    await expect
        .poll(
            async () => {
                const items = await listMessages(org, created.conversation_id);
                return items.some((item) => item.text === "rpl16 site message");
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const items = await listMessages(org, created.conversation_id);
    expect(items.every((item) => item.can_reply === false)).toBe(true);
    const context = await loginAs("operator");
    const page = await context.newPage();
    const conversation = new WhatsappConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, created.conversation_id);
    const row = messageRow(page, "rpl16 site message");
    await expect(row).toBeVisible({ timeout: 30_000 });
    await dismissNotificationsPrompt(page);
    await openMessageActions(page, row);
    await expect(
        page.getByRole("menuitem", { name: t("conversation.reply.copy") }),
    ).toBeVisible();
    await expect(
        page.getByRole("menuitem", { name: t("conversation.reply.action") }),
    ).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Alt+r");
    await expect(banner(page)).toHaveCount(0);
    await doubleClickOutsideBubble(page, row);
    await expect(banner(page)).toHaveCount(0);
});

reactivityTest(
    "[RPL-16-PERSONAL] personal line cites and receives quotes including from the phone @matrix @matrix-off",
    async ({ world, actors, sink }, testInfo) => {
        const contact = world.contact("c1");
        const line = world.integrations.w3;
        const mobile = testInfo.project.name.startsWith("mobile");
        const session = await actors.a.newContext({
            viewport: mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 },
            colorScheme: projectTheme(testInfo),
        });
        await session.context.addInitScript((theme: string) => {
            try {
                localStorage.setItem("poph-console.theme", theme);
            } catch {
                return;
            }
        }, projectTheme(testInfo));
        await sink.inbound.text(line.instance, {
            id: "rpl16-personal-orig",
            jid: contact.jid,
            text: "rpl16 personal original",
            pushName: contact.name,
        });
        let conversationId = "";
        await expect
            .poll(
                async () => {
                    const found = await world.findConversation(contact, { line: "w3" });
                    conversationId = found?.id ?? "";
                    return conversationId;
                },
                { timeout: 30_000 },
            )
            .not.toBe("");
        await session.gotoRoute(`inbox/internal/line/${conversationId}`);
        const historyRegion = session.page.getByRole("list", {
            name: t("conversation.historyLabel"),
        });
        await expect(
            historyRegion.getByText("rpl16 personal original", { exact: true }),
        ).toBeVisible({ timeout: 30_000 });
        await dismissNotificationsPrompt(session.page);

        await sink.inbound.text(line.instance, {
            id: "rpl16-personal-device",
            jid: contact.jid,
            fromMe: true,
            text: "rpl16 personal device reply",
            reply: {
                stanzaId: "rpl16-personal-orig",
                participant: contact.jid,
                quotedMessage: { conversation: "rpl16 personal original" },
            },
        });
        const deviceRow = messageRow(session.page, "rpl16 personal device reply");
        await expect(deviceRow).toBeVisible({ timeout: 30_000 });
        await expect(replyQuote(deviceRow)).toContainText(contact.name);
        await expect(replyQuote(deviceRow)).toContainText("rpl16 personal original");

        await sink.inbound.text(line.instance, {
            id: "rpl16-personal-contact-reply",
            jid: contact.jid,
            pushName: contact.name,
            text: "rpl16 personal contact reply",
            reply: {
                stanzaId: "rpl16-personal-device",
                participant: `${line.number}@s.whatsapp.net`,
                quotedMessage: { conversation: "rpl16 personal device reply" },
            },
        });
        const contactReplyRow = messageRow(session.page, "rpl16 personal contact reply");
        await expect(contactReplyRow).toBeVisible({ timeout: 30_000 });
        await expect(replyQuote(contactReplyRow)).toContainText(
            t("conversation.reply.youDevice"),
        );
        await expect(replyQuote(contactReplyRow)).toContainText("rpl16 personal device reply");

        const originalRow = messageRow(session.page, "rpl16 personal original").first();
        await chooseReply(session.page, originalRow);
        await expect(banner(session.page)).toHaveAttribute(
            "aria-label",
            t("conversation.reply.replyingTo", { name: contact.name }),
        );
        await sendReplyText(session.page, "rpl16 personal console answer");
        const consoleRow = messageRow(session.page, "rpl16 personal console answer");
        await expect(consoleRow).toBeVisible({ timeout: 30_000 });
        await expect(replyQuote(consoleRow)).toContainText(contact.name);
        await expect(replyQuote(consoleRow)).toContainText("rpl16 personal original");
        const record = await waitForOutboundText(sink, line.instance, "rpl16 personal console answer");
        expect(record.quoteApplied).toBe(true);
        const quoted = record.quoted as Record<string, unknown>;
        expect((quoted.key as Record<string, unknown>).id).toBe("rpl16-personal-orig");
        expect((quoted.key as Record<string, unknown>).participant).toBe(contact.jid);
        expect("fromMe" in (quoted.key as Record<string, unknown>)).toBe(false);
        expect((quoted.message as Record<string, unknown>).conversation).toBe(
            "rpl16 personal original",
        );
    },
);
