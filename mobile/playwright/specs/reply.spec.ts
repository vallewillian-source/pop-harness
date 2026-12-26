import type { Page } from "@playwright/test";
import { expect, test } from "../fixtures/app";
import { t } from "../../../console/playwright/fixtures/i18n";
import type { MessageRecord } from "../../../console/playwright/harness/reactivity-seed";
import {
    LOAD_TIMEOUT,
    LONG_QUOTED_TEXT,
    THUMB_BASE64,
    assetBytes,
    bubbleCenter,
    captureScreenshot,
    deliverReplyWebhook,
    expectTheme,
    openConversation,
    pollMessages,
    setupReplyWorld,
    touchDrag,
    touchLongPress,
    waitForConversation,
    waitForMessageByText,
} from "../fixtures/reply";

interface AttachmentJson {
    name?: string | null;
    extraction_reason?: string | null;
    kind?: string | null;
    mime?: string | null;
    media_state?: string | null;
}

interface MessageJson extends MessageRecord {
    attachments?: AttachmentJson[] | null;
    can_reply?: boolean;
    reply?: {
        message_id?: string | null;
        state?: string;
        kind?: string;
        text?: string | null;
        file_name?: string | null;
        protected?: boolean;
        thumbnail?: { mime?: string; data?: string } | null;
    } | null;
}

async function waitForPasswordAttachment(
    world: Parameters<typeof pollMessages>[0],
    conversationId: string,
    name: string,
): Promise<MessageJson> {
    let found: MessageJson | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const items = await world.actions.messages("b", conversationId);
                    found = items.find((item) =>
                        ((item.attachments as AttachmentJson[] | null) ?? []).some(
                            (attachment) =>
                                attachment.name === name &&
                                attachment.extraction_reason === "password",
                        ),
                    ) as MessageJson | undefined;
                    return found !== undefined;
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return found as MessageJson;
}

async function fullSwipe(
    page: Page,
    bubbleTestId: string,
): Promise<{ x: number; y: number }> {
    const { point } = await bubbleCenter(page, bubbleTestId);
    await touchDrag(page, point, { x: point.x + 120, y: point.y });
    return point;
}

test("[RPL18-01] touch swipe full, short and vertical, long press sheet and cancel keeping the draft", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupReplyWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RPL18 Swipe ${world.suffix}`);
    const originalText = `RPL18-01 original ${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: `rpl18-01-in-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForMessageByText(world, conversation.id, originalText);
    const bubbleTestId = `conversation-message-bubble-${original.id}`;

    await fullSwipe(page, bubbleTestId);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("conversation-composer-reply-banner-cancel").click();
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    const { point } = await bubbleCenter(page, bubbleTestId);
    await touchDrag(page, point, { x: point.x + 40, y: point.y });
    await page.waitForTimeout(350);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    await touchDrag(page, point, { x: point.x + 36, y: point.y + 36 });
    await page.waitForTimeout(350);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    await page.getByTestId(bubbleTestId).click();
    await page.waitForTimeout(600);
    await expect(page.getByTestId("message-sheet")).toHaveCount(0);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    await touchLongPress(page, point, 560);
    await expect(page.getByTestId("message-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);
    await page.getByTestId("message-sheet-reply").click();
    await expect(page.getByTestId("conversation-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const bannerQuote = page.getByTestId("conversation-composer-reply-banner-quote");
    await expect(bannerQuote).toBeVisible();
    await expect(
        page.getByTestId("conversation-composer-reply-banner-quote-line"),
    ).toContainText(originalText);
    await expect(
        page.getByTestId("conversation-composer-reply-banner-quote-name"),
    ).toHaveText(contact.name);
    await expect(
        page.getByTestId("conversation-composer-reply-banner-announcement"),
    ).toHaveText(t("conversation.reply.replyingTo", { name: contact.name }));

    const draftText = `RPL18-01 draft ${world.suffix}`;
    const input = page.getByTestId("conversation-composer-input");
    await input.fill(draftText);
    await page.getByTestId("conversation-composer-reply-banner-cancel").click();
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);
    await expect(input).toHaveValue(draftText);

    await fullSwipe(page, bubbleTestId);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(input).toHaveValue(draftText);
    await expect(
        page.getByTestId("conversation-composer-reply-banner-quote-line"),
    ).toContainText(originalText);
    await captureScreenshot(page, testInfo, `rpl18-01-banner-${testInfo.project.name}.png`);
});

test("[RPLFIX-01] swipe reply keeps working at the current message position after the composer closes", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org } = await setupReplyWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RPLFIX Position ${world.suffix}`);
    const originalText = `RPLFIX-01 position ${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: `rplfix-pos-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await openConversation(page, openMobile, org.id, conversation.id);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForMessageByText(world, conversation.id, originalText);
    const bubbleTestId = `conversation-message-bubble-${original.id}`;
    const banner = page.getByTestId("conversation-composer-reply-banner");

    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    const openPosition = await bubbleCenter(page, bubbleTestId);
    await page.getByTestId("conversation-composer-reply-banner-cancel").click();
    await expect(banner).toHaveCount(0);
    const closedPosition = await bubbleCenter(page, bubbleTestId);
    expect(closedPosition.point.y).toBeGreaterThan(openPosition.point.y + 20);
    expect(
        openPosition.point.y < closedPosition.box.y ||
            openPosition.point.y > closedPosition.box.y + closedPosition.box.height,
    ).toBe(true);

    await page.waitForTimeout(350);
    await touchDrag(page, openPosition.point, {
        x: openPosition.point.x + 120,
        y: openPosition.point.y,
    });
    await page.waitForTimeout(350);
    await expect(banner).toHaveCount(0);

    await touchDrag(page, closedPosition.point, {
        x: closedPosition.point.x + 120,
        y: closedPosition.point.y,
    });
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
});

test("[RPLFIX-01] swipe reply works on the first touch while the composer is focused", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org } = await setupReplyWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RPLFIX Focused ${world.suffix}`);
    const originalText = `RPLFIX-01 focused ${world.suffix}`;
    await world.inbound("w2", contact, {
        text: originalText,
        id: `rplfix-focused-${world.suffix}`,
    });
    const conversation = await waitForConversation(world, contact);
    await openConversation(page, openMobile, org.id, conversation.id);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForMessageByText(world, conversation.id, originalText);
    const bubbleTestId = `conversation-message-bubble-${original.id}`;
    const banner = page.getByTestId("conversation-composer-reply-banner");
    const input = page.getByTestId("conversation-composer-input");
    const inputFocused = () => input.evaluate((element) => document.activeElement === element);

    await input.click();
    expect(await inputFocused()).toBe(true);
    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);

    await page.getByTestId("conversation-composer-reply-banner-cancel").click();
    await expect(banner).toHaveCount(0);
    await input.click();
    expect(await inputFocused()).toBe(true);
    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);
});

test("[RPLFIX-01] replying again to the same message focuses the composer after cancel, with the banner open and after sending", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org } = await setupReplyWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`RPLFIX Focus ${world.suffix}`);
    const originalText = `RPLFIX-01 focus ${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: `rplfix-focus-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await openConversation(page, openMobile, org.id, conversation.id);
    await expect(page.getByText(originalText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const original = await waitForMessageByText(world, conversation.id, originalText);
    const bubbleTestId = `conversation-message-bubble-${original.id}`;
    const banner = page.getByTestId("conversation-composer-reply-banner");
    const input = page.getByTestId("conversation-composer-input");
    const inputFocused = () => input.evaluate((element) => document.activeElement === element);

    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);

    await page.getByTestId("conversation-composer-reply-banner-cancel").click();
    await expect(banner).toHaveCount(0);
    await input.evaluate((element) => (element as HTMLTextAreaElement).blur());
    expect(await inputFocused()).toBe(false);
    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);

    await input.evaluate((element) => (element as HTMLTextAreaElement).blur());
    expect(await inputFocused()).toBe(false);
    const { point } = await bubbleCenter(page, bubbleTestId);
    await touchLongPress(page, point, 560);
    await expect(page.getByTestId("message-sheet-reply")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("message-sheet-reply").click();
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);

    const replyText = `RPLFIX-01 answer ${world.suffix}`;
    await input.fill(replyText);
    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(banner).toHaveCount(0);
    await input.evaluate((element) => (element as HTMLTextAreaElement).blur());
    expect(await inputFocused()).toBe(false);
    await fullSwipe(page, bubbleTestId);
    await expect(banner).toBeVisible({ timeout: LOAD_TIMEOUT });
    expect(await inputFocused()).toBe(true);
});

test("[RPL18-02] quote tap jumps to the original with a highlight and shows the state notices", async ({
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
    );
    const contact = world.addContact(`RPL18 Jump ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const firstId = `rpl18-02-first-${world.suffix}`;
    const firstText = `RPL18-02 first ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText, id: firstId });
    const conversation = await waitForConversation(world, contact);
    for (let index = 2; index <= 24; index += 1) {
        await world.inbound("w2", contact, {
            text: `RPL18-02 filler ${index} ${world.suffix}`,
            id: `rpl18-02-filler-${index}-${world.suffix}`,
        });
    }
    const linkedText = `RPL18-02 linked reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-02-linked-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: linkedText,
        quote: {
            stanzaId: firstId,
            participant: contact.jid,
            quotedMessage: { conversation: firstText },
        },
    });
    const missingText = `RPL18-02 missing reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-02-missing-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: missingText,
        quote: {
            stanzaId: `rpl18-02-gone-${world.suffix}`,
            participant: contact.jid,
            quotedMessage: { conversation: "Forgotten original" },
        },
    });
    const otherChatText = `RPL18-02 other chat reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-02-other-chat-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: otherChatText,
        quote: {
            stanzaId: `rpl18-02-status-${world.suffix}`,
            participant: contact.jid,
            remoteJid: "status@broadcast",
            quotedMessage: { conversation: "Status snippet" },
        },
    });
    const otherConversationText = `RPL18-02 other conversation reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-02-other-conv-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: otherConversationText,
        quote: {
            stanzaId: `rpl18-02-other-conv-orig-${world.suffix}`,
            participant: contact.jid,
            quotedMessage: { conversation: "Earlier original" },
        },
    });
    const messages = await pollMessages(world, conversation.id, (items) => {
        const texts = items.map((item) => item.text ?? "");
        return (
            texts.includes(linkedText) &&
            texts.includes(missingText) &&
            texts.includes(otherChatText) &&
            texts.includes(otherConversationText)
        );
    });
    const otherConversation = messages.find((item) => item.text === otherConversationText);
    if (otherConversation === undefined) {
        throw new Error("other conversation reply was not stored");
    }
    await page.route(
        /\/admin\/v1\/orgs\/[^/]+\/conversations\/[^/]+\/messages(?:\?.*)?$/,
        async (route) => {
            if (route.request().method() !== "GET") {
                await route.fallback();
                return;
            }
            const response = await route.fetch();
            const body = (await response.json()) as { items?: MessageJson[] };
            for (const item of body.items ?? []) {
                if (item.id === otherConversation.id && item.reply !== null && item.reply !== undefined) {
                    item.reply.state = "other_conversation";
                    item.reply.message_id = null;
                }
            }
            await route.fulfill({
                status: response.status(),
                headers: response.headers(),
                body: JSON.stringify(body),
            });
        },
    );

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);

    const linked = await waitForMessageByText(world, conversation.id, linkedText);
    const linkedQuote = page.getByTestId(`conversation-message-quote-${linked.id}`);
    await expect(linkedQuote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-message-quote-${linked.id}-line`)).toContainText(
        firstText,
    );
    await linkedQuote.tap();
    const highlight = page.getByTestId(
        `conversation-message-highlight-${await messageIdOf(world, conversation.id, firstText)}`,
    );
    await expect(highlight).toBeVisible({ timeout: LOAD_TIMEOUT });
    const highlightBackground = await highlight.evaluate((element) => getComputedStyle(element).backgroundColor);
    expect(highlightBackground).toBe(theme === "dark" ? "rgb(55, 44, 26)" : "rgb(242, 217, 166)");
    await expect
        .poll(async () => highlight.count(), { timeout: 5000 })
        .toBe(0);

    const missing = await waitForMessageByText(world, conversation.id, missingText);
    await page.getByTestId(`conversation-message-quote-${missing.id}`).tap();
    await expect(page.getByTestId("conversation-reply-notice")).toContainText(
        t("conversation.reply.missing"),
        { timeout: LOAD_TIMEOUT },
    );

    const otherChat = await waitForMessageByText(world, conversation.id, otherChatText);
    await page.getByTestId(`conversation-message-quote-${otherChat.id}`).tap();
    await expect(page.getByTestId("conversation-reply-notice")).toContainText(
        t("conversation.reply.otherChat"),
        { timeout: LOAD_TIMEOUT },
    );

    const otherConversationRow = await waitForMessageByText(
        world,
        conversation.id,
        otherConversationText,
    );
    await page.getByTestId(`conversation-message-quote-${otherConversationRow.id}`).tap();
    await expect(page.getByTestId("conversation-reply-notice")).toContainText(
        t("conversation.reply.otherConversation"),
        { timeout: LOAD_TIMEOUT },
    );
});

async function messageIdOf(
    world: Parameters<typeof pollMessages>[0],
    conversationId: string,
    text: string,
): Promise<string> {
    const found = await waitForMessageByText(world, conversationId, text);
    return found.id;
}

test("[RPL18-03] a server without can_reply hides reply actions and keeps quotes and sending", async ({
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
    );
    const contact = world.addContact(`RPL18 Old ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `RPL18-03 original ${world.suffix}`;
    const originalId = `rpl18-03-orig-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalId });
    const conversation = await waitForConversation(world, contact);
    const replyText = `RPL18-03 reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-03-reply-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: replyText,
        quote: {
            stanzaId: originalId,
            participant: contact.jid,
            quotedMessage: { conversation: originalText },
        },
    });
    await pollMessages(world, conversation.id, (items) =>
        items.some((item) => item.text === replyText),
    );
    await page.route(
        /\/admin\/v1\/orgs\/[^/]+\/conversations\/[^/]+\/messages(?:\?.*)?$/,
        async (route) => {
            if (route.request().method() !== "GET") {
                await route.fallback();
                return;
            }
            const response = await route.fetch();
            const body = (await response.json()) as { items?: MessageJson[] };
            for (const item of body.items ?? []) {
                delete item.can_reply;
            }
            await route.fulfill({
                status: response.status(),
                headers: response.headers(),
                body: JSON.stringify(body),
            });
        },
    );
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const replyMessage = await waitForMessageByText(world, conversation.id, replyText);
    const original = await waitForMessageByText(world, conversation.id, originalText);
    const quote = page.getByTestId(`conversation-message-quote-${replyMessage.id}`);
    await expect(quote).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`conversation-message-quote-${replyMessage.id}-line`),
    ).toContainText(originalText);

    const { point } = await bubbleCenter(page, `conversation-message-bubble-${original.id}`);
    await touchDrag(page, point, { x: point.x + 120, y: point.y });
    await page.waitForTimeout(400);
    await expect(page.getByTestId("conversation-composer-reply-banner")).toHaveCount(0);

    await touchLongPress(page, point, 560);
    await expect(page.getByTestId("message-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("message-sheet-reply")).toHaveCount(0);
    await expect(page.getByTestId("message-sheet-copy")).toBeVisible();
    await page.getByTestId("message-sheet-backdrop").click({ position: { x: 5, y: 5 } });
    await expect(page.getByTestId("message-sheet")).toHaveCount(0, { timeout: LOAD_TIMEOUT });

    await quote.tap();
    await expect(page.getByTestId(`conversation-message-highlight-${original.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const draftText = `RPL18-03 plain ${world.suffix}`;
    await page.getByTestId("conversation-composer-input").fill(draftText);
    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(draftText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await waitForOutboundTextCheck(sink, instance, draftText);
});

async function waitForOutboundTextCheck(
    sink: Parameters<typeof deliverReplyWebhook>[0]["sink"],
    instance: string,
    text: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.some(
                    (record) => record.kind === "sendText" && (record.text ?? "").includes(text),
                );
            },
            { timeout: 60_000 },
        )
        .toBe(true);
}

type MatrixItem = {
    rule: string;
    responseText: string;
    stanzaId: string;
    quotedMessage: Record<string, unknown>;
    expectName: string | null;
    expectText: string;
    icon: boolean;
    thumbnail?: "plain" | "sticker" | "none";
    play?: boolean;
    duration?: string;
    clampLines?: number;
    lock?: boolean;
    unavailable?: boolean;
};

test("[RPL18-04] inbound quotes C1 to C14 render the block in the app", async ({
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
    );
    const contact = world.addContact(`RPL18 Matrix ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const startText = `RPL18-04 start ${world.suffix}`;
    await world.inbound("w2", contact, { text: startText, id: `rpl18-04-start-${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    const lockedId = `rpl18-04-locked-${world.suffix}`;
    await world.inbound("w2", contact, {
        document: {
            bytes: assetBytes("password-protected.pdf"),
            mimetype: "application/pdf",
            fileName: "locked-original.pdf",
        },
        id: lockedId,
    });
    await waitForPasswordAttachment(world, conversation.id, "locked-original.pdf");

    const matrix: MatrixItem[] = [
        {
            rule: "C1",
            responseText: `RPL18-04 c1 ${world.suffix}`,
            stanzaId: `rpl18-04-c1-${world.suffix}`,
            quotedMessage: { conversation: "Do you have it in blue?" },
            expectName: contact.name,
            expectText: "Do you have it in blue?",
            icon: false,
        },
        {
            rule: "C2",
            responseText: `RPL18-04 c2 ${world.suffix}`,
            stanzaId: `rpl18-04-c2-${world.suffix}`,
            quotedMessage: { conversation: LONG_QUOTED_TEXT },
            expectName: contact.name,
            expectText: LONG_QUOTED_TEXT,
            icon: false,
            clampLines: 3,
        },
        {
            rule: "C3",
            responseText: `RPL18-04 c3 caption ${world.suffix}`,
            stanzaId: `rpl18-04-c3-${world.suffix}`,
            quotedMessage: {
                imageMessage: {
                    mimetype: "image/jpeg",
                    caption: "Is this the one?",
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: contact.name,
            expectText: "Is this the one?",
            icon: true,
            thumbnail: "plain",
        },
        {
            rule: "C3",
            responseText: `RPL18-04 c3 plain ${world.suffix}`,
            stanzaId: `rpl18-04-c3b-${world.suffix}`,
            quotedMessage: {
                imageMessage: { mimetype: "image/jpeg", jpegThumbnail: THUMB_BASE64 },
            },
            expectName: contact.name,
            expectText: t("conversation.media.kind.image"),
            icon: true,
            thumbnail: "plain",
        },
        {
            rule: "C4",
            responseText: `RPL18-04 c4 ${world.suffix}`,
            stanzaId: `rpl18-04-c4-${world.suffix}`,
            quotedMessage: {
                videoMessage: {
                    mimetype: "video/mp4",
                    caption: "Product demo",
                    seconds: 18,
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: contact.name,
            expectText: "Product demo",
            icon: true,
            thumbnail: "plain",
            play: true,
            duration: "0:18",
        },
        {
            rule: "C5",
            responseText: `RPL18-04 c5 ${world.suffix}`,
            stanzaId: `rpl18-04-c5-${world.suffix}`,
            quotedMessage: {
                videoMessage: {
                    mimetype: "video/mp4",
                    gifPlayback: true,
                    seconds: 2,
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: contact.name,
            expectText: t("conversation.reply.gif"),
            icon: true,
            thumbnail: "plain",
        },
        {
            rule: "C6",
            responseText: `RPL18-04 c6 ${world.suffix}`,
            stanzaId: `rpl18-04-c6-${world.suffix}`,
            quotedMessage: {
                stickerMessage: { mimetype: "image/webp", jpegThumbnail: THUMB_BASE64 },
            },
            expectName: contact.name,
            expectText: t("conversation.media.kind.sticker"),
            icon: true,
            thumbnail: "sticker",
        },
        {
            rule: "C7",
            responseText: `RPL18-04 c7 ${world.suffix}`,
            stanzaId: `rpl18-04-c7-${world.suffix}`,
            quotedMessage: {
                audioMessage: { mimetype: "audio/ogg; codecs=opus", ptt: true, seconds: 32 },
            },
            expectName: contact.name,
            expectText: t("conversation.media.badge.voice"),
            icon: true,
            duration: "0:32",
        },
        {
            rule: "C8",
            responseText: `RPL18-04 c8 ${world.suffix}`,
            stanzaId: `rpl18-04-c8-${world.suffix}`,
            quotedMessage: {
                audioMessage: { mimetype: "audio/mpeg", ptt: false, seconds: 185 },
            },
            expectName: contact.name,
            expectText: t("conversation.media.kind.audio"),
            icon: true,
            duration: "3:05",
        },
        {
            rule: "C9",
            responseText: `RPL18-04 c9 ${world.suffix}`,
            stanzaId: `rpl18-04-c9-${world.suffix}`,
            quotedMessage: {
                documentMessage: {
                    mimetype: "application/pdf",
                    fileName: "price-table.pdf",
                },
            },
            expectName: contact.name,
            expectText: "price-table.pdf",
            icon: true,
        },
        {
            rule: "C10",
            responseText: `RPL18-04 c10 ${world.suffix}`,
            stanzaId: lockedId,
            quotedMessage: {
                documentMessage: {
                    mimetype: "application/pdf",
                    fileName: "locked-original.pdf",
                },
            },
            expectName: contact.name,
            expectText: "locked-original.pdf",
            icon: true,
            lock: true,
        },
        {
            rule: "C11",
            responseText: `RPL18-04 location ${world.suffix}`,
            stanzaId: `rpl18-04-location-${world.suffix}`,
            quotedMessage: { locationMessage: { degreesLatitude: -22.9 } },
            expectName: contact.name,
            expectText: t("conversation.reply.location"),
            icon: true,
        },
        {
            rule: "C11",
            responseText: `RPL18-04 contact ${world.suffix}`,
            stanzaId: `rpl18-04-contact-${world.suffix}`,
            quotedMessage: { contactMessage: { displayName: "Rpl Contact Card" } },
            expectName: contact.name,
            expectText: t("conversation.reply.contact"),
            icon: true,
        },
        {
            rule: "C11",
            responseText: `RPL18-04 poll ${world.suffix}`,
            stanzaId: `rpl18-04-poll-${world.suffix}`,
            quotedMessage: { pollCreationMessage: { name: "Rpl Poll" } },
            expectName: contact.name,
            expectText: t("conversation.reply.poll"),
            icon: true,
        },
        {
            rule: "C11",
            responseText: `RPL18-04 other ${world.suffix}`,
            stanzaId: `rpl18-04-other-${world.suffix}`,
            quotedMessage: { unusualMessage: { value: 1 } },
            expectName: contact.name,
            expectText: t("conversation.reply.unsupported"),
            icon: true,
        },
        {
            rule: "C12",
            responseText: `RPL18-04 c12 ${world.suffix}`,
            stanzaId: `rpl18-04-c12-${world.suffix}`,
            quotedMessage: {
                imageMessage: {
                    mimetype: "image/jpeg",
                    caption: "Saved summary",
                    jpegThumbnail: THUMB_BASE64,
                },
            },
            expectName: contact.name,
            expectText: "Saved summary",
            icon: true,
            thumbnail: "plain",
        },
        {
            rule: "C13",
            responseText: `RPL18-04 c13 ${world.suffix}`,
            stanzaId: `rpl18-04-c13-${world.suffix}`,
            quotedMessage: { extendedTextMessage: { text: "" } },
            expectName: null,
            expectText: t("conversation.reply.unavailable"),
            icon: false,
            unavailable: true,
        },
        {
            rule: "C14",
            responseText: `RPL18-04 c14 ${world.suffix}`,
            stanzaId: `rpl18-04-c14-${world.suffix}`,
            quotedMessage: {
                extendedTextMessage: {
                    text: "Yes, by Friday.",
                    contextInfo: {
                        stanzaId: `rpl18-04-inner-${world.suffix}`,
                        participant: contact.jid,
                        quotedMessage: { conversation: "Inner must not render" },
                    },
                },
            },
            expectName: contact.name,
            expectText: "Yes, by Friday.",
            icon: false,
        },
    ];

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(startText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    for (const item of matrix) {
        await deliverReplyWebhook({
            sink,
            instance,
            id: `rpl18-04-in-${item.stanzaId}`,
            jid: contact.jid,
            pushName: contact.name,
            text: item.responseText,
            quote: {
                stanzaId: item.stanzaId,
                participant: contact.jid,
                quotedMessage: item.quotedMessage,
            },
        });
        await expect(page.getByText(item.responseText, { exact: true })).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        const message = await waitForMessageByText(world, conversation.id, item.responseText);
        const quote = page.getByTestId(`conversation-message-quote-${message.id}`);
        await expect(quote).toBeVisible({ timeout: LOAD_TIMEOUT });
        const line = page.getByTestId(`conversation-message-quote-${message.id}-line`);
        await expect(line).toContainText(item.expectText);
        if (item.expectName === null) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-name`),
            ).toHaveCount(0);
        } else {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-name`),
            ).toHaveText(item.expectName);
        }
        if (item.icon) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-icon`),
            ).toBeVisible();
        } else {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-icon`),
            ).toHaveCount(0);
        }
        if (item.thumbnail === undefined) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-thumbnail`),
            ).toHaveCount(0);
        } else {
            const thumb = page.getByTestId(
                `conversation-message-quote-${message.id}-thumbnail`,
            );
            await expect(thumb).toBeVisible();
            const image = page.getByTestId(
                `conversation-message-quote-${message.id}-thumbnail-image`,
            );
            await expect(image).toBeVisible();
            const box = await image.boundingBox();
            if (item.thumbnail === "sticker") {
                expect(Math.round(box?.width ?? 0)).toBe(36);
                expect(Math.round(box?.height ?? 0)).toBe(36);
            } else {
                expect(Math.round((await thumb.boundingBox())?.width ?? 0)).toBe(48);
            }
        }
        if (item.play === true) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-thumbnail-play`),
            ).toBeVisible();
        } else if (item.thumbnail !== undefined) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-thumbnail-play`),
            ).toHaveCount(0);
        }
        if (item.duration !== undefined) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-duration`),
            ).toContainText(item.duration);
        }
        if (item.lock === true) {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}-icon`),
            ).toBeVisible();
            const storedMessage = message as unknown as {
                reply?: { protected?: boolean } | null;
            };
            expect(storedMessage.reply?.protected).toBe(true);
        }
        if (item.clampLines !== undefined) {
            const metrics = await line.evaluate((element) => {
                const style = getComputedStyle(element);
                return {
                    lineHeight: Number.parseFloat(style.lineHeight),
                    height: element.getBoundingClientRect().height,
                };
            });
            expect(metrics.height).toBeLessThanOrEqual(metrics.lineHeight * item.clampLines + 2);
        }
        if (item.unavailable === true) {
            const italic = await line.evaluate((element) => getComputedStyle(element).fontStyle);
            expect(italic).toBe("italic");
        }
        if (item.rule === "C14") {
            await expect(
                page.getByTestId(`conversation-message-quote-${message.id}`),
            ).not.toContainText("Inner must not render");
        }
    }
});

test("[RPL18-05] reply block and banner fit 320 and 390 px in both themes without horizontal scroll", async ({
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
    );
    const contact = world.addContact(`RPL18 Layout ${world.suffix}`);
    const instance = world.integrations.w2.instance;
    const originalText = `RPL18-05 original with a longer sentence ${world.suffix}`;
    const originalId = `rpl18-05-orig-${world.suffix}`;
    await world.inbound("w2", contact, { text: originalText, id: originalId });
    const conversation = await waitForConversation(world, contact);
    const replyText = `RPL18-05 reply ${world.suffix}`;
    await deliverReplyWebhook({
        sink,
        instance,
        id: `rpl18-05-reply-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        text: replyText,
        quote: {
            stanzaId: originalId,
            participant: contact.jid,
            quotedMessage: { conversation: originalText },
        },
    });
    const reply = await waitForMessageByText(world, conversation.id, replyText);
    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    for (const width of [390, 320]) {
        await page.setViewportSize({ width, height: 844 });
        await expect
            .poll(
                () =>
                    page.evaluate(() => ({
                        document: document.documentElement.scrollWidth,
                        body: document.body.scrollWidth,
                        inner: window.innerWidth,
                    })),
                { timeout: 10_000 },
            )
            .toEqual({ document: width, body: width, inner: width });

        const quote = page.getByTestId(`conversation-message-quote-${reply.id}`);
        await expect(quote).toBeVisible();
        const quoteBox = await quote.boundingBox();
        expect(quoteBox?.x ?? -1).toBeGreaterThanOrEqual(0);
        expect((quoteBox?.x ?? 0) + (quoteBox?.width ?? 0)).toBeLessThanOrEqual(width);
        expect(quoteBox?.height ?? 0).toBeGreaterThanOrEqual(48);
        const barBox = await page
            .getByTestId(`conversation-message-quote-${reply.id}-bar`)
            .boundingBox();
        expect(Math.round(barBox?.width ?? 0)).toBe(3);
        const nameStyle = await page
            .getByTestId(`conversation-message-quote-${reply.id}-name`)
            .evaluate((element) => {
                const style = getComputedStyle(element);
                return { fontSize: style.fontSize, lineHeight: style.lineHeight };
            });
        expect(nameStyle).toEqual({ fontSize: "12px", lineHeight: "16px" });
        const lineStyle = await page
            .getByTestId(`conversation-message-quote-${reply.id}-line`)
            .evaluate((element) => {
                const style = getComputedStyle(element);
                return { fontSize: style.fontSize, lineHeight: style.lineHeight };
            });
        expect(lineStyle).toEqual({ fontSize: "12px", lineHeight: "17px" });

        const original = await waitForMessageByText(world, conversation.id, originalText);
        const { point } = await bubbleCenter(
            page,
            `conversation-message-bubble-${original.id}`,
        );
        await touchDrag(page, point, { x: Math.min(point.x + 120, width - 8), y: point.y });
        await expect(page.getByTestId("conversation-composer-reply-banner")).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        const banner = page.getByTestId("conversation-composer-reply-banner");
        const bannerBox = await banner.boundingBox();
        expect(bannerBox?.x ?? -1).toBeGreaterThanOrEqual(0);
        expect((bannerBox?.x ?? 0) + (bannerBox?.width ?? 0)).toBeLessThanOrEqual(width);
        const cancelBox = await page
            .getByTestId("conversation-composer-reply-banner-cancel")
            .boundingBox();
        expect(Math.round(cancelBox?.width ?? 0)).toBe(44);
        expect(Math.round(cancelBox?.height ?? 0)).toBe(44);
        const bannerQuote = page.getByTestId("conversation-composer-reply-banner-quote");
        const bannerQuoteBox = await bannerQuote.boundingBox();
        expect(bannerQuoteBox?.height ?? 0).toBeGreaterThanOrEqual(48);
        expect((bannerQuoteBox?.x ?? 0) + (bannerQuoteBox?.width ?? 0)).toBeLessThanOrEqual(width);

        await captureScreenshot(
            page,
            testInfo,
            `rpl18-05-layout-${testInfo.project.name}-${width}.png`,
        );
        await page.getByTestId("conversation-composer-reply-banner-cancel").click();
        await expect(banner).toHaveCount(0);
    }
});
