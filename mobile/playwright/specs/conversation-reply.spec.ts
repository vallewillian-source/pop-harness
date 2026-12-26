import type { Page } from "@playwright/test";
import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";
import {
    assetBytes,
    attachFiles,
    bubbleCenter,
    deliverReplyWebhook,
    expectValidQuoted,
    openInbox,
    pollMessages,
    quotedOf,
    setupReplyWorld,
    touchDrag,
    waitForMessageByText as waitForReplyMessageByText,
    waitForOutboundMedia,
    waitForOutboundText,
} from "../fixtures/reply";

const LOAD_TIMEOUT = 30_000;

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
    line: "w1" | "w2" | "w3",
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
    await expect(page.getByTestId("conversation-composer-slot")).toBeVisible();
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

test("[CNV-06] composer sends text through the channel and the Evolution stub receives exactly one message", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, operator, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Reply ${world.suffix}`);
    const inboundText = `CNV-06 inbound ${world.suffix}`;
    await world.inbound("w2", contact, { text: inboundText, id: `cnv06-in-${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w2");
    const instance = world.integrations.w2.instance;

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(inboundText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-control-strip")).toBeVisible();
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("inbox.noAssistant"),
    );
    const stripBox = await page.getByTestId("conversation-control-strip").boundingBox();
    expect(stripBox?.height).toBeLessThanOrEqual(39);
    expect(stripBox?.height).toBe(36);
    const barBox = await page.getByTestId("conversation-composer").boundingBox();
    expect(barBox?.height).toBeLessThanOrEqual(56);
    expect(barBox?.height).toBe(56);
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripQueuedBadge"),
    );
    await expect(page.getByTestId("conversation-control-sheet-title")).toHaveText(
        t("inbox.noAssistant"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });

    const replyText = `CNV-06 reply ${world.suffix}`;
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill(replyText);
    await expect(page.getByTestId("conversation-composer-context")).toHaveText(
        t("conversation.composerHumanHint", { name: operator.name }),
    );
    await expect(page.getByTestId("conversation-composer-send")).toHaveAttribute(
        "aria-label",
        t("conversation.send"),
    );
    await page.getByTestId("conversation-composer-send").click();

    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("b", conversation.id);
                return items.filter((item) => item.text === replyText).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(1);
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.filter(
                    (record) =>
                        record.kind === "sendText" &&
                        (record.text ?? "").includes(replyText),
                ).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(1);
    await page.waitForTimeout(500);
    const outbound = await sink.outbound(instance);
    expect(
        outbound.filter(
            (record) => record.kind === "sendText" && (record.text ?? "").includes(replyText),
        ),
    ).toHaveLength(1);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return detail.assignee_id;
        })
        .toBe(operator.actorId);
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripHumanBadge"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-composer-input")).toHaveValue("");
    expect(
        await page.locator('[data-testid^="conversation-composer-optimistic-"]').count(),
    ).toBe(0);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-06-composer-${testInfo.project.name}.png`),
    });
});

test("[CNV-07] control strip takes over the conversation, enables the composer and hands back to the AI", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, operator, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Ownership ${world.suffix}`);
    const inboundText = `CNV-07 inbound ${world.suffix}`;
    await world.inbound("w1", contact, { text: inboundText, id: `cnv07-in-${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w1");
    const agentName = world.integrations.w1.agentName ?? "";

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripAiTitle", { agent: agentName }),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripAiBadge"),
    );
    await expect(page.getByTestId("conversation-control-body")).toHaveText(
        t("conversation.stripAiBody"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(
        page.getByTestId("conversation-composer-send"),
    ).toHaveAttribute("aria-label", t("conversation.sendAndTakeover"));

    await page.getByTestId("conversation-control-takeover").click();
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripHumanBadge"),
    );
    await expect(page.getByTestId("conversation-control-body")).toHaveText(
        t("conversation.stripHumanBody", { agent: agentName }),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill(`CNV-07 draft ${world.suffix}`);
    await expect(input).toHaveValue(`CNV-07 draft ${world.suffix}`);
    await expect(page.getByText(t("conversation.composerHumanHint", { name: operator.name }))).toBeVisible();
    await expect(page.getByTestId("conversation-composer-send")).toHaveAttribute(
        "aria-label",
        t("conversation.send"),
    );
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return detail.assignee_id;
        })
        .toBe(operator.actorId);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-07-takeover-${testInfo.project.name}.png`),
    });

    await input.fill("");
    await page.getByTestId("conversation-control-handback").click();
    await expect(page.getByTestId("conversation-handback-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(t("conversation.handbackConfirmTitle"))).toBeVisible();
    await expect(page.getByText(t("conversation.handbackConfirmBody"))).toBeVisible();
    await page.getByTestId("conversation-handback-confirm").click();

    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripAiTitle", { agent: agentName }),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripAiBadge"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-handback-sheet")).toHaveCount(0);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return {
                assignee: detail.assignee_id,
                status: detail.status,
                agent_id: detail["agent_id"] ?? null,
            };
        })
        .toEqual({
            assignee: null,
            status: "open",
            agent_id: world.integrations.w1.agentId,
        });
    await page.screenshot({
        path: testInfo.outputPath(`cnv-07-handback-${testInfo.project.name}.png`),
    });
});

interface ReplyJson {
    message_id?: string | null;
    state?: string;
    kind?: string;
    text?: string | null;
    file_name?: string | null;
    delivery?: string | null;
}

interface MessageWithReply {
    id: string;
    text?: string | null;
    can_reply?: boolean;
    reply?: ReplyJson | null;
    attachments?: Array<{ name?: string | null }> | null;
}

async function readMessages(
    world: ReactivityWorld,
    conversationId: string,
    actor: "a" | "b" = "b",
): Promise<MessageWithReply[]> {
    return (await world.actions.messages(actor, conversationId)) as unknown as MessageWithReply[];
}

async function waitForReplyMessage(
    world: ReactivityWorld,
    conversationId: string,
    predicate: (item: MessageWithReply) => boolean,
    actor: "a" | "b" = "b",
): Promise<MessageWithReply> {
    let found: MessageWithReply | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const items = await readMessages(world, conversationId, actor);
                    found = items.find(predicate);
                    return found !== undefined;
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return found as MessageWithReply;
}

async function tapQuoteToOpenReply(
    page: Page,
    bubbleTestId: string,
    width: number,
): Promise<void> {
    const { point } = await bubbleCenter(page, bubbleTestId);
    await touchDrag(page, point, { x: Math.min(point.x + 120, width - 8), y: point.y });
    await expect(page.getByTestId("conversation-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
}

test("[CNV-08] swipe reply sends text with a valid quote and links the bubble to the original", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, operator, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Reply Text ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `CNV-08 original ${world.suffix}`;
    const originalExternalId = `cnv08-original-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalExternalId });
    const conversation = await waitForConversation(world, contact, "w2");
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForReplyMessageByText(world, conversation.id, originalText);

    await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
    const banner = page.getByTestId("conversation-composer-reply-banner");
    await expect(page.getByTestId("conversation-composer-reply-banner-quote-name")).toHaveText(
        contact.name,
    );
    await expect(page.getByTestId("conversation-composer-reply-banner-quote-line")).toContainText(
        originalText,
    );
    const replyText = `CNV-08 reply ${world.suffix}`;
    await page.getByTestId("conversation-composer-input").fill(replyText);
    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(banner).toHaveCount(0);
    const outbound = await waitForOutboundText(sink, instance, replyText);
    await expectValidQuoted(sink, instance, outbound, {
        id: originalExternalId,
        remoteJid: contact.jid,
        participant: contact.jid,
    });
    const quoted = quotedOf(outbound) as Record<string, unknown>;
    expect((quoted["message"] as Record<string, unknown>)["conversation"]).toBe(originalText);

    const stored = await waitForReplyMessage(
        world,
        conversation.id,
        (item) => item.text === replyText,
    );
    expect(stored.can_reply).toBe(true);
    expect(stored.reply).toMatchObject({
        message_id: original.id,
        state: "linked",
        kind: "text",
        text: originalText,
        delivery: "sent",
    });
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversation.id);
                return detail.assignee_id;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(operator.actorId);

    const quote = page.getByTestId(`conversation-message-quote-${stored.id}`);
    await expect(quote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-message-quote-${stored.id}-name`)).toHaveText(
        contact.name,
    );
    await expect(page.getByTestId(`conversation-message-quote-${stored.id}-line`)).toContainText(
        originalText,
    );
    await quote.tap();
    await expect(page.getByTestId(`conversation-message-highlight-${original.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.screenshot({
        path: testInfo.outputPath(`cnv-08-text-reply-${testInfo.project.name}.png`),
    });
});

test("[CNV-09] file reply with a quote sends the quote only with the first of several files", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Reply Files ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `CNV-09 original ${world.suffix}`;
    const originalExternalId = `cnv09-original-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalExternalId });
    const conversation = await waitForConversation(world, contact, "w2");
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForReplyMessageByText(world, conversation.id, originalText);

    await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
    await attachFiles(page, "conversation-composer-attach", [
        { name: "cnv09-photo.jpg", mimeType: "image/jpeg", buffer: assetBytes("tiny.jpg") },
        { name: "cnv09-note.pdf", mimeType: "application/pdf", buffer: assetBytes("tiny.pdf") },
    ]);
    await expect(page.getByText("cnv09-photo.jpg").first()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText("cnv09-note.pdf").first()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("conversation-composer-input").fill(`CNV-09 caption ${world.suffix}`);
    await page.getByTestId("conversation-composer-send").click();

    const photoRecord = await waitForOutboundMedia(sink, instance, "cnv09-photo.jpg");
    const pdfRecord = await waitForOutboundMedia(sink, instance, "cnv09-note.pdf");
    await expectValidQuoted(sink, instance, photoRecord, {
        id: originalExternalId,
        remoteJid: contact.jid,
        participant: contact.jid,
    });
    expect(quotedOf(photoRecord)).not.toBeNull();
    expect(quotedOf(pdfRecord)).toBeNull();
    expect(photoRecord["caption"]).toBe(`CNV-09 caption ${world.suffix}`);
    expect(pdfRecord["caption"] ?? "").toBe("");

    const stored = await waitForReplyMessage(
        world,
        conversation.id,
        (item) =>
            (item.attachments ?? []).some((attachment) => attachment.name === "cnv09-photo.jpg") &&
            item.reply !== null &&
            item.reply !== undefined,
    );
    expect(stored.reply).toMatchObject({
        message_id: original.id,
        state: "linked",
        kind: "text",
        text: originalText,
        delivery: "sent",
    });
    const storedFiles = await waitForReplyMessage(
        world,
        conversation.id,
        (item) =>
            (item.attachments ?? []).some((attachment) => attachment.name === "cnv09-note.pdf"),
    );
    expect(storedFiles.reply ?? null).toBeNull();
    await expect
        .poll(
            async () => {
                const items = await readMessages(world, conversation.id);
                return items.filter((item) =>
                    (item.attachments ?? []).some((attachment) =>
                        ["cnv09-photo.jpg", "cnv09-note.pdf"].includes(attachment.name ?? ""),
                    ),
                ).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(2);
    await expect
        .poll(
            async () => {
                const items = await readMessages(world, conversation.id);
                const photo = items.find((item) =>
                    (item.attachments ?? []).some(
                        (attachment) => attachment.name === "cnv09-photo.jpg",
                    ),
                );
                return photo?.reply?.delivery ?? "";
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe("sent");

    const quote = page.getByTestId(`conversation-message-quote-${stored.id}`);
    await expect(quote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-message-quote-${stored.id}-line`)).toContainText(
        originalText,
    );
    await page.screenshot({
        path: testInfo.outputPath(`cnv-09-file-reply-${testInfo.project.name}.png`),
    });
});

test("[CNV-10] photo, video, audio and document replies carry the quote to the simulator", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Reply Media ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `CNV-10 original ${world.suffix}`;
    const originalExternalId = `cnv10-original-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalExternalId });
    const conversation = await waitForConversation(world, contact, "w2");
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForReplyMessageByText(world, conversation.id, originalText);

    const mp4 = Buffer.alloc(24);
    mp4.writeUInt32BE(24, 0);
    mp4.write("ftyp", 4, "ascii");
    mp4.write("isom", 8, "ascii");
    mp4.writeUInt32BE(512, 12);
    mp4.write("isomiso2", 16, "ascii");
    const mp3 = Buffer.concat([
        Buffer.from("ID3\x04\x00\x00\x00\x00\x00\x00", "latin1"),
        Buffer.alloc(256, 0xff),
    ]);
    const files = [
        { name: "cnv10-photo.jpg", mimeType: "image/jpeg", buffer: assetBytes("tiny.jpg") },
        { name: "cnv10-clip.mp4", mimeType: "video/mp4", buffer: mp4 },
        { name: "cnv10-sound.mp3", mimeType: "audio/mpeg", buffer: mp3 },
        { name: "cnv10-doc.pdf", mimeType: "application/pdf", buffer: assetBytes("tiny.pdf") },
    ];
    for (const file of files) {
        await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
        await attachFiles(page, "conversation-composer-attach", [file]);
        await expect(page.getByText(file.name).first()).toBeVisible({ timeout: LOAD_TIMEOUT });
        await page.getByTestId("conversation-composer-send").click();
        const record = await waitForOutboundMedia(sink, instance, file.name);
        await expectValidQuoted(sink, instance, record, {
            id: originalExternalId,
            remoteJid: contact.jid,
            participant: contact.jid,
        });
        await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0, {
            timeout: LOAD_TIMEOUT,
        });
        const stored = await waitForReplyMessage(
            world,
            conversation.id,
            (item) =>
                (item.attachments ?? []).some((attachment) => attachment.name === file.name) &&
                item.reply !== null &&
                item.reply !== undefined,
        );
        expect(stored.reply).toMatchObject({
            message_id: original.id,
            state: "linked",
            kind: "text",
            text: originalText,
        });
        await expect
            .poll(
                async () => {
                    const items = await readMessages(world, conversation.id);
                    const found = items.find((item) =>
                        (item.attachments ?? []).some(
                            (attachment) => attachment.name === file.name,
                        ),
                    );
                    return found?.reply?.delivery ?? "";
                },
                { timeout: LOAD_TIMEOUT },
            )
            .toBe("sent");
        const quote = page.getByTestId(`conversation-message-quote-${stored.id}`);
        await expect(quote).toBeVisible({ timeout: LOAD_TIMEOUT });
        await expect(
            page.getByTestId(`conversation-message-quote-${stored.id}-line`),
        ).toContainText(originalText);
    }
    await page.screenshot({
        path: testInfo.outputPath(`cnv-10-media-replies-${testInfo.project.name}.png`),
    });
});

test("[CNV-11] a failed send keeps the same quote on retry", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Retry ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `CNV-11 original ${world.suffix}`;
    const originalExternalId = `cnv11-original-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalExternalId });
    const conversation = await waitForConversation(world, contact, "w2");
    const original = await waitForReplyMessageByText(world, conversation.id, originalText);

    const replyText = `CNV-11 retry ${world.suffix}`;
    const sentBodies: Array<Record<string, unknown>> = [];
    let attempts = 0;
    await page.route(
        /\/admin\/v1\/orgs\/[^/]+\/conversations\/[^/]+\/messages(?:\?.*)?$/,
        async (route) => {
            if (route.request().method() !== "POST") {
                await route.fallback();
                return;
            }
            attempts += 1;
            sentBodies.push(route.request().postDataJSON() as Record<string, unknown>);
            if (attempts === 1) {
                await route.fulfill({
                    status: 503,
                    contentType: "application/json",
                    body: JSON.stringify({ code: "storage_unavailable", message: "temporary" }),
                });
                return;
            }
            await route.continue();
        },
    );
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
    await page.getByTestId("conversation-composer-input").fill(replyText);
    await page.getByTestId("conversation-composer-send").click();
    const retry = page.locator('[data-testid^="conversation-composer-retry-"]').first();
    await expect(retry).toBeVisible({ timeout: LOAD_TIMEOUT });
    const optimisticQuote = page
        .locator('[data-testid^="conversation-composer-optimistic-quote-"]')
        .first();
    await expect(optimisticQuote).toBeVisible();
    await expect(optimisticQuote).toContainText(originalText);
    await expect(page.getByTestId("conversation-composer-error")).toHaveText(
        t("conversation.sendFailed"),
    );
    await retry.click();
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect.poll(() => sentBodies.length, { timeout: 15_000 }).toBe(2);
    for (const body of sentBodies) {
        expect(body["reply_to_message_id"]).toBe(original.id);
        expect(body["text"]).toBe(replyText);
    }
    expect(sentBodies[0]?.["client_message_id"]).toBe(sentBodies[1]?.["client_message_id"]);
    const outbound = await waitForOutboundText(sink, instance, replyText);
    await expectValidQuoted(sink, instance, outbound, {
        id: originalExternalId,
        remoteJid: contact.jid,
        participant: contact.jid,
    });
    const stored = await waitForReplyMessage(
        world,
        conversation.id,
        (item) => item.text === replyText,
    );
    expect(stored.reply).toMatchObject({
        message_id: original.id,
        state: "linked",
        kind: "text",
        text: originalText,
    });
    await expect(page.getByTestId(`conversation-message-quote-${stored.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.locator('[data-testid^="conversation-composer-optimistic-"]')).toHaveCount(0);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-11-retry-${testInfo.project.name}.png`),
    });
});

test("[CNV-12] switching conversations keeps the draft and the quote per conversation", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contactA = world.addContact(`CNV Draft A ${world.suffix}`);
    const contactB = world.addContact(`CNV Draft B ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalA = `CNV-12 original A ${world.suffix}`;
    const originalAExternal = `cnv12-a-${world.suffix}`;
    await world.inbound("w2", contactA, { text: originalA, id: originalAExternal });
    const conversationA = await waitForConversation(world, contactA, "w2");
    await world.inbound("w2", contactB, {
        text: `CNV-12 marker B ${world.suffix}`,
        id: `cnv12-b-${world.suffix}`,
    });
    const conversationB = await waitForConversation(world, contactB, "w2");
    const original = await waitForReplyMessageByText(world, conversationA.id, originalA);

    await openInbox(page, openMobile, org.id);
    await expectTheme(page, theme);
    const rowA = page.getByTestId(`conversation-row-${conversationA.id}`);
    const rowB = page.getByTestId(`conversation-row-${conversationB.id}`);
    await expect(rowA).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(rowB).toBeVisible({ timeout: LOAD_TIMEOUT });
    await rowA.click();
    await expectTitleName(page, contactA.name);
    await expect(page.getByText(originalA, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
    const draftText = `CNV-12 draft A ${world.suffix}`;
    await page.getByTestId("conversation-composer-input").fill(draftText);
    await page.getByTestId("conversation-header-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox$`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(rowB).toBeVisible({ timeout: LOAD_TIMEOUT });
    await rowB.click();
    await expectTitleName(page, contactB.name);
    await expect(page.getByTestId("conversation-composer-input")).toHaveValue("");
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    await page.getByTestId("conversation-header-back").click();
    await expect(rowA).toBeVisible({ timeout: LOAD_TIMEOUT });
    await rowA.click();
    await expectTitleName(page, contactA.name);
    await expect(page.getByTestId("conversation-composer-input")).toHaveValue(draftText);
    const banner = page.getByTestId("conversation-composer-reply-banner");
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-composer-reply-banner-quote-line")).toContainText(
        originalA,
    );
    await expect(
        page.getByTestId("conversation-composer-reply-banner-quote-name"),
    ).toHaveText(contactA.name);

    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(draftText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(banner).toHaveCount(0);
    const outbound = await waitForOutboundText(sink, instance, draftText);
    await expectValidQuoted(sink, instance, outbound, {
        id: originalAExternal,
        remoteJid: contactA.jid,
        participant: contactA.jid,
    });
});

async function expectTitleName(page: Page, name: string): Promise<void> {
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-header-name")).toHaveText(name, {
        timeout: LOAD_TIMEOUT,
    });
}

test("[CNV-13] personal line replies quote the contact and show You (from the phone) for device messages", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, theme } = await setupReplyWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        { actorKey: "a", orgKey: "x" },
    );
    const contact = world.addContact(`CNV Personal ${world.suffix}`);
    const instance = world.integrations.w3.instance;
    const contactText = `CNV-13 contact original ${world.suffix}`;
    const contactExternal = `cnv13-contact-${world.suffix}`;
    await world.inbound("w3", contact, { text: contactText, id: contactExternal });
    const phoneText = `CNV-13 phone original ${world.suffix}`;
    const phoneExternal = `cnv13-phone-${world.suffix}`;
    await world.inbound("w3", contact, {
        fromMe: true,
        text: phoneText,
        id: phoneExternal,
    });
    const conversation = await waitForConversation(world, contact, "w3");
    const deviceReplyText = `CNV-13 contact reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `cnv13-device-reply-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: deviceReplyText,
        quote: {
            stanzaId: phoneExternal,
            participant: contact.jid,
            fromMe: true,
            quotedMessage: { conversation: phoneText },
        },
    });
    await pollMessages(
        world,
        conversation.id,
        (items) => items.some((item) => item.text === deviceReplyText),
        "a",
    );

    await openMobile(
        `/orgs/${encodeURIComponent(org.id)}/internal/line/${encodeURIComponent(conversation.id)}`,
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expectTheme(page, theme);
    await expect(page.getByText(contactText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const deviceReply = await waitForReplyMessageByText(world, conversation.id, deviceReplyText, "a");
    const deviceQuote = page.getByTestId(`conversation-message-quote-${deviceReply.id}`);
    await expect(deviceQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`conversation-message-quote-${deviceReply.id}-name`),
    ).toHaveText(t("conversation.reply.youDevice"));
    await expect(
        page.getByTestId(`conversation-message-quote-${deviceReply.id}-line`),
    ).toContainText(phoneText);

    const original = await waitForReplyMessageByText(world, conversation.id, contactText, "a");
    await tapQuoteToOpenReply(page, `conversation-message-bubble-${original.id}`, 390);
    await expect(page.getByTestId("conversation-composer-reply-banner-quote-name")).toHaveText(
        contact.name,
    );
    const replyText = `CNV-13 personal reply ${world.suffix}`;
    await page.getByTestId("conversation-composer-input").fill(replyText);
    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const outbound = await waitForOutboundText(sink, instance, replyText);
    await expectValidQuoted(sink, instance, outbound, {
        id: contactExternal,
        remoteJid: contact.jid,
        participant: contact.jid,
    });
    const stored = await waitForReplyMessage(
        world,
        conversation.id,
        (item) => item.text === replyText,
        "a",
    );
    expect(stored.reply).toMatchObject({
        message_id: original.id,
        state: "linked",
        kind: "text",
        text: contactText,
    });
    await expect(page.getByTestId(`conversation-message-quote-${stored.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.screenshot({
        path: testInfo.outputPath(`cnv-13-personal-line-${testInfo.project.name}.png`),
    });
});
