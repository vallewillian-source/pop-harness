import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator } from "@playwright/test";
import { expect, test, type ReactivityActorSession } from "../fixtures/reactivity";
import { t } from "../fixtures/i18n";
import type {
    ConversationRecord,
    ReactivityContact,
    ReactivityWorld,
} from "../harness/reactivity-seed";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PNG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.png"));
const LIVE_TIMEOUT = 5_000;

function buildPdf(text: string): Buffer {
    const escaped = text.replace(/[\\()]/g, (character) => `\\${character}`);
    const page = `BT /F1 18 Tf 20 80 Td (${escaped}) Tj ET`;
    const objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 144] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        `<< /Length ${page.length} >>\nstream\n${page}\nendstream`,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let output = "%PDF-1.4\n";
    const offsets: number[] = [];
    objects.forEach((object, index) => {
        offsets.push(output.length);
        output += `${index + 1} 0 obj\n${object}\nendobj\n`;
    });
    const xref = output.length;
    output += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
    for (const offset of offsets) {
        output += `${String(offset).padStart(10, "0")} 00000 n \n`;
    }
    output += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    return Buffer.from(output, "latin1");
}

async function openInbox(session: ReactivityActorSession): Promise<void> {
    await session.gotoInbox();
    await expect(session.ui.listRegion()).toBeVisible({ timeout: 30_000 });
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
                found = await world.findConversation(contact, { line });
                return found?.id ?? "";
            },
            { timeout: LIVE_TIMEOUT },
        )
        .not.toBe("");
    if (found === null) {
        throw new Error("conversation was not created by the inbound message");
    }
    return found;
}

async function settleAgentReply(world: ReactivityWorld, conversationId: string): Promise<void> {
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("m", conversationId);
                return items.some(
                    (item) => item.origin === "agent" && item.direction === "out",
                );
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(true);
}

async function badgeCount(badge: Locator): Promise<number> {
    const texts = await badge.evaluateAll((nodes) =>
        nodes.map((node) => node.textContent ?? ""),
    );
    const text = texts[0] ?? "0";
    return Number.parseInt(text, 10) || 0;
}

async function shellUnreadCount(session: ReactivityActorSession): Promise<number> {
    return badgeCount(session.ui.shellInboxCount());
}

async function rowUnreadCount(session: ReactivityActorSession, name: string): Promise<number> {
    return badgeCount(session.ui.rowUnread(name));
}

async function rowOrder(session: ReactivityActorSession): Promise<string[]> {
    return session.ui
        .rows()
        .evaluateAll((rows) => rows.map((row) => row.getAttribute("data-conversation-id") ?? ""));
}

async function attachDeviceStateScreenshot(
    operator: ReactivityActorSession,
    conversationId: string,
    messageText: string,
    stripTitle: string,
    testInfo: {
        project: { name: string };
        attach: (
            name: string,
            options: { body: Buffer; contentType: string },
        ) => Promise<unknown>;
    },
    name: string,
): Promise<void> {
    const mobile = testInfo.project.name.startsWith("mobile");
    const dark = testInfo.project.name.endsWith("dark");
    const session = await operator.newContext({
        viewport: mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 },
        colorScheme: dark ? "dark" : "light",
    });
    await session.gotoConversation(conversationId);
    await expect(session.ui.messageItem(messageText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(session.ui.controlStripTitle()).toHaveText(stripTitle, {
        timeout: LIVE_TIMEOUT,
    });
    await testInfo.attach(name, {
        body: await session.page.screenshot(),
        contentType: "image/png",
    });
}

async function agentReplyCount(world: ReactivityWorld, conversationId: string): Promise<number> {
    const items = await world.actions.messages("m", conversationId);
    return items.filter((item) => item.origin === "agent" && item.direction === "out").length;
}

async function waitForMessage(
    world: ReactivityWorld,
    conversationId: string,
    text: string,
): Promise<string> {
    let foundId = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("m", conversationId);
                const match = items.find((item) => item.text === text);
                foundId = match?.id ?? "";
                return foundId;
            },
            { timeout: LIVE_TIMEOUT },
        )
        .not.toBe("");
    return foundId;
}

test("[WA-01] inbound text from a new contact appears live in the list, counters and Shell @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const operator = actors.a;
    const manager = actors.m;
    await openInbox(manager);
    await openInbox(operator);
    await expect(manager.ui.scopeTabCount(t("inbox.presetAllShort"))).toHaveText("0");
    await expect(manager.ui.scopeTabCount(t("inbox.presetAiShort"))).toHaveText("0");
    await expect(operator.ui.scopeTabCount(t("inbox.presetAllShort"))).toHaveText("0");
    const managerShellBefore = await shellUnreadCount(manager);
    const operatorShellBefore = await shellUnreadCount(operator);
    const text = `wa01 first message ${world.suffix}`;

    await world.inbound("w1", contact, { text });

    for (const observer of [manager, operator]) {
        await expect(observer.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
        await expect(observer.ui.rowName(contact.name)).toHaveText(contact.name);
        await expect(observer.ui.rowPreview(contact.name)).toContainText(text, {
            timeout: LIVE_TIMEOUT,
        });
        await expect(observer.ui.rowTime(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
        await expect(observer.ui.rowOwnerBadge(contact.name, "ai")).toBeVisible({
            timeout: LIVE_TIMEOUT,
        });
        await expect(observer.ui.section("active").locator("li.poph-conv-item")).toHaveCount(1, {
            timeout: LIVE_TIMEOUT,
        });
        await expect(observer.ui.scopeTabCount(t("inbox.presetAllShort"))).toHaveText("1", {
            timeout: LIVE_TIMEOUT,
        });
        await expect(observer.ui.scopeTabCount(t("inbox.presetAiShort"))).toHaveText("1", {
            timeout: LIVE_TIMEOUT,
        });
    }
    await expect
        .poll(() => shellUnreadCount(manager), { timeout: LIVE_TIMEOUT })
        .toBe(managerShellBefore + 1);
    await expect
        .poll(() => shellUnreadCount(operator), { timeout: LIVE_TIMEOUT })
        .toBe(operatorShellBefore + 1);
});

test("[WA-02] inbound to an existing AI conversation moves it to the top and raises unread @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const first = world.contact("c1");
    const second = world.contact("c2");
    await world.inbound("w1", first, { text: `wa02 first ${world.suffix}` });
    const target = await waitForConversation(world, first, "w1");
    await settleAgentReply(world, target.id);
    await world.inbound("w1", second, { text: `wa02 second ${world.suffix}` });
    const other = await waitForConversation(world, second, "w1");
    await settleAgentReply(world, other.id);
    await world.actions.read("a", target.id);
    await openInbox(operator);
    await expect(operator.ui.row(first.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.row(second.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    const beforeOrder = await rowOrder(operator);
    expect(beforeOrder.indexOf(other.id)).toBeLessThan(beforeOrder.indexOf(target.id));
    const unreadBefore = await rowUnreadCount(operator, first.name);
    expect(unreadBefore).toBe(0);
    const shellBefore = await shellUnreadCount(operator);
    const repliesBefore = await agentReplyCount(world, target.id);
    const recorder = await operator.createRecorder();
    const text = `wa02 follow up ${world.suffix}`;

    await world.inbound("w1", first, { text });

    await expect(operator.ui.rowPreview(first.name)).toContainText(text, {
        timeout: LIVE_TIMEOUT,
    });
    await expect
        .poll(async () => (await rowOrder(operator))[0], { timeout: LIVE_TIMEOUT })
        .toBe(target.id);
    const inboundId = await waitForMessage(world, target.id, text);
    const messageEvent = await recorder.waitFor(
        "message.created",
        (event) =>
            event.conversation_id === target.id && event.payload.message_id === inboundId,
        LIVE_TIMEOUT,
    );
    await recorder.waitFor(
        "conversation.updated",
        (event) => event.conversation_id === target.id && event.seq > messageEvent.seq,
        LIVE_TIMEOUT,
    );
    await expect
        .poll(() => agentReplyCount(world, target.id), { timeout: LIVE_TIMEOUT })
        .toBeGreaterThan(repliesBefore);
    await expect
        .poll(
            async () => (await world.actions.conversation("a", target.id)).unread,
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(unreadBefore + 1);
    await expect
        .poll(() => rowUnreadCount(operator, first.name), { timeout: LIVE_TIMEOUT })
        .toBe(unreadBefore + 1);
    await expect
        .poll(() => shellUnreadCount(operator), { timeout: LIVE_TIMEOUT })
        .toBe(shellBefore + 1);
});

test("[WA-03] inbound to an open conversation auto-reads without adding unread @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const listContext = await operator.newContext();
    const contact = world.contact("c1");
    const firstText = `wa03 first ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText });
    const conversation = await waitForConversation(world, contact, "w2");
    await openInbox(listContext);
    await expect(listContext.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    const recorder = await operator.createRecorder();
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(firstText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect
        .poll(() => rowUnreadCount(listContext, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
    const initialRead = await recorder.waitFor(
        "read.updated",
        (event) =>
            event.conversation_id === conversation.id && event.payload.actor_id === operator.actorId,
        LIVE_TIMEOUT,
    );
    const dividerBefore = (await operator.ui.unreadDivider().count())
        ? await operator.ui.unreadDivider().first().textContent()
        : null;
    const secondText = `wa03 second ${world.suffix}`;

    await world.inbound("w2", contact, { text: secondText });

    await expect(operator.ui.messageItem(secondText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.messageItem(secondText)).toHaveCount(1);
    await expect(operator.ui.incomingBubbles()).toHaveCount(2, { timeout: LIVE_TIMEOUT });
    const secondRead = await recorder.waitFor(
        "read.updated",
        (event) =>
            event.seq > initialRead.seq &&
            event.conversation_id === conversation.id &&
            event.payload.actor_id === operator.actorId,
        LIVE_TIMEOUT,
    );
    expect(secondRead.kind).toBe("read.updated");
    await expect
        .poll(() => rowUnreadCount(listContext, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
    await expect
        .poll(
            async () => (await world.actions.conversation("a", conversation.id)).unread,
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(0);
    const dividerAfter = (await operator.ui.unreadDivider().count())
        ? await operator.ui.unreadDivider().first().textContent()
        : null;
    expect(dividerAfter).toBe(dividerBefore);
});

test("[WA-04] inbound image shows the thumbnail, the panel attachment and the list preview @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w2", contact, { text: `wa04 seed ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w2");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(`wa04 seed ${world.suffix}`)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelContextEmpty()).toBeVisible({ timeout: LIVE_TIMEOUT });
    const caption = `wa04 caption ${world.suffix}`;
    const fileName = "wa04-photo.png";

    await world.inbound("w2", contact, {
        image: { bytes: PNG_BYTES, mimetype: "image/png", fileName },
        text: caption,
    });

    const bubble = operator.ui.messageItem(caption);
    await expect(bubble).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(bubble.locator("img.poph-conv-msg__preview-image")).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(bubble.locator(".poph-conv-msg__file-name")).toHaveText(fileName, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelAttachment(fileName)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.rowPreview(contact.name)).toContainText(caption, {
        timeout: LIVE_TIMEOUT,
    });
});

test("[WA-05] inbound PDF shows the document bubble with download and the panel attachment @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w2", contact, { text: `wa05 seed ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w2");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(`wa05 seed ${world.suffix}`)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelContextEmpty()).toBeVisible({ timeout: LIVE_TIMEOUT });
    const caption = `wa05 caption ${world.suffix}`;
    const fileName = "wa05-invoice.pdf";

    await world.inbound("w2", contact, {
        document: { bytes: buildPdf("wa05 invoice body"), mimetype: "application/pdf", fileName },
        text: caption,
    });

    const bubble = operator.ui.messageItem(caption);
    await expect(bubble).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(bubble.locator(".poph-conv-msg__file-name")).toHaveText(fileName, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(bubble.getByRole("button", { name: t("conversation.downloadAttachment") })).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelAttachment(fileName)).toBeVisible({ timeout: LIVE_TIMEOUT });
});

test("[WA-06] inbound reaction on an outbound message adds the reaction chip @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w3", contact, { text: `wa06 customer ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w3");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(`wa06 customer ${world.suffix}`)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    const echoId = `wa06-echo-${world.suffix}`;
    const echoText = `wa06 outbound ${world.suffix}`;
    await world.inbound("w3", contact, { fromMe: true, text: echoText, id: echoId });
    await expect(operator.ui.messageItem(echoText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    const recorder = await operator.createRecorder();

    await world.inbound("w3", contact, {
        reaction: { targetId: echoId, targetFromMe: true, emoji: "👍" },
    });

    await expect(operator.ui.reactionPill(echoText, "👍", 1)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await recorder.waitFor(
        "message.reactions",
        (event) => event.conversation_id === conversation.id,
        LIVE_TIMEOUT,
    );
});

test("[WA-07] inbound reaction removal clears the reaction chip @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w3", contact, { text: `wa07 customer ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w3");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(`wa07 customer ${world.suffix}`)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    const echoId = `wa07-echo-${world.suffix}`;
    const echoText = `wa07 outbound ${world.suffix}`;
    await world.inbound("w3", contact, { fromMe: true, text: echoText, id: echoId });
    await expect(operator.ui.messageItem(echoText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await world.inbound("w3", contact, {
        reaction: { targetId: echoId, targetFromMe: true, emoji: "👍" },
    });
    await expect(operator.ui.reactionPill(echoText, "👍", 1)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });

    await world.inbound("w3", contact, {
        reaction: { targetId: echoId, targetFromMe: true, emoji: "" },
    });

    await expect
        .poll(() => operator.ui.anyReactionPill(echoText).count(), { timeout: LIVE_TIMEOUT })
        .toBe(0);
});

test("[WA-08] inbound reaction on a conversation not open yet is present when it opens @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w3", contact, { text: `wa08 customer ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w3");
    const echoId = `wa08-echo-${world.suffix}`;
    const echoText = `wa08 outbound ${world.suffix}`;
    await world.inbound("w3", contact, { fromMe: true, text: echoText, id: echoId });
    await openInbox(operator);
    await expect(operator.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    const recorder = await operator.createRecorder();

    await world.inbound("w3", contact, {
        reaction: { targetId: echoId, targetFromMe: true, emoji: "😮" },
    });
    await recorder.waitFor(
        "message.reactions",
        (event) => event.conversation_id === conversation.id,
        LIVE_TIMEOUT,
    );
    await operator.gotoConversation(conversation.id);

    await expect(operator.ui.messageItem(echoText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.reactionPill(echoText, "😮", 1)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.page.locator(".poph-reaction-error")).toHaveCount(0);
    await expect(operator.page.locator(".poph-conv-banner")).toHaveCount(0);
    await expect(operator.page.locator(".poph-inbox-error")).toHaveCount(0);
});

test("[WA-09] inbound text to a closed conversation reopens it live across list, view and panel @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const manager = actors.m;
    const operator = actors.a;
    await world.inbound("w1", contact, { text: `wa09 seed ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w1");
    await settleAgentReply(world, conversation.id);
    await world.actions.read("m", conversation.id);
    await world.actions.close("m", conversation.id);
    await openInbox(manager);
    const managerClosed = await manager.newContext();
    await openInbox(managerClosed);
    await managerClosed.ui.tabClosed().click();
    await expect(managerClosed.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(manager.ui.row(contact.name)).toHaveCount(0);
    await expect(manager.ui.closedTodayLink()).toBeVisible({ timeout: LIVE_TIMEOUT });
    const closedTabBefore = await managerClosed.ui.scopeTabCount(t("inbox.presetClosedShort")).textContent();
    const shellBefore = await shellUnreadCount(manager);
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.panelReopenButton()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.headerReopenButton()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.composerReopenHint()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.controlStripWithOwner("closed")).toBeVisible({ timeout: LIVE_TIMEOUT });
    const text = `wa09 reopened ${world.suffix}`;

    await world.inbound("w1", contact, { text });

    await expect(manager.ui.section("active").locator("li.poph-conv-item")).toHaveCount(1, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(manager.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(manager.ui.rowPreview(contact.name)).toContainText(text, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(manager.ui.rowOwnerBadge(contact.name, "ai")).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(manager.ui.closedTodayLink()).toContainText(
        t("inbox.closedToday", { count: 0 }),
        { timeout: LIVE_TIMEOUT },
    );
    await expect
        .poll(
            async () =>
                Number.parseInt(
                    (await managerClosed.ui.scopeTabCount(t("inbox.presetClosedShort")).textContent()) ??
                        "",
                    10,
                ),
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(Number.parseInt(closedTabBefore ?? "0", 10) - 1);
    await expect(managerClosed.ui.row(contact.name)).toHaveCount(0, { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.messageItem(text)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.headerReopenButton()).toHaveCount(0, { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.composerInput()).toBeEnabled({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.composerHint()).toHaveText(t("conversation.composerAssumeHint"), {
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelReopenButton()).toHaveCount(0, { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.panelCloseButton()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.panelOwnerValue()).toHaveText(world.integrations.w1.agentName ?? "", {
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.panelOwnerStatus()).toHaveText(
        t("conversation.ownerAiStatus"),
        { timeout: LIVE_TIMEOUT },
    );
    await expect
        .poll(() => shellUnreadCount(manager), { timeout: LIVE_TIMEOUT })
        .toBe(shellBefore + 1);
});

test("[WA-10] inbound text to a closed assistant-less conversation reopens it to the last assignee @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const manager = actors.m;
    const assignee = actors.b;
    await world.inbound("w2", contact, { text: `wa10 seed ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w2");
    await world.actions.assign("m", conversation.id, "b");
    await world.actions.read("b", conversation.id);
    await world.actions.close("m", conversation.id);
    await openInbox(assignee);
    await assignee.ui.tabMine().click();
    await expect(assignee.ui.tabMine()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(assignee.ui.row(contact.name)).toHaveCount(0);
    await expect(assignee.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0");
    await openInbox(manager);
    const recorder = await assignee.createRecorder();
    const shellBefore = await shellUnreadCount(assignee);
    const text = `wa10 back to assignee ${world.suffix}`;

    await world.inbound("w2", contact, { text });

    const inboundId = await waitForMessage(world, conversation.id, text);
    const messageEvent = await recorder.waitFor(
        "message.created",
        (event) =>
            event.conversation_id === conversation.id &&
            event.payload.message_id === inboundId,
        LIVE_TIMEOUT,
    );
    const reopenEvent = await recorder.waitFor(
        "conversation.updated",
        (event) =>
            event.conversation_id === conversation.id && event.seq > messageEvent.seq,
        LIVE_TIMEOUT,
    );
    expect(reopenEvent.seq).toBeGreaterThan(messageEvent.seq);
    await expect(assignee.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(assignee.ui.rowPreview(contact.name)).toContainText(text, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(assignee.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: LIVE_TIMEOUT,
    });
    await expect
        .poll(() => assignee.ui.documentTitle(), { timeout: LIVE_TIMEOUT })
        .toMatch(/^\(1\) /);
    await expect
        .poll(() => shellUnreadCount(assignee), { timeout: LIVE_TIMEOUT })
        .toBe(shellBefore + 1);
    await expect(manager.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
});

test("[WA-11] inbound pushName change updates the row, header and panel contact live @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    const initialText = `wa11 seed ${world.suffix}`;
    await world.inbound("w1", contact, { text: initialText });
    const conversation = await waitForConversation(world, contact, "w1");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(initialText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.rowName(contact.name)).toHaveText(contact.name, {
        timeout: LIVE_TIMEOUT,
    });
    const recorder = await operator.createRecorder();
    const newName = `Renamed ${contact.name} ${world.suffix}`;
    const text = `wa11 renamed ${world.suffix}`;

    await world.inbound("w1", contact, { text, pushName: newName });

    const inboundId = await waitForMessage(world, conversation.id, text);
    const messageEvent = await recorder.waitFor(
        "message.created",
        (event) =>
            event.conversation_id === conversation.id &&
            event.payload.message_id === inboundId,
        LIVE_TIMEOUT,
    );
    await recorder.waitFor(
        "conversation.updated",
        (event) =>
            event.conversation_id === conversation.id && event.seq > messageEvent.seq,
        LIVE_TIMEOUT,
    );
    await expect(operator.ui.row(newName)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.rowName(newName)).toHaveText(newName, { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.headerTitle()).toHaveText(newName, { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.panel().getByText(newName, { exact: true })).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
});

test("[WA-12] contact avatar change updates the row, header and panel live @reactivity", async () => {
    test.skip(
        true,
        "WA-12 fallback per PRD §10: server test conversation_avatars.rs plus Console component tests InboxList.test.tsx and ConversationView.test.tsx cover conversation.avatar on the contact avatar at the row (A7) and header (B5), while the panel (C1) shows the owner/assistant avatar; the E2E sink URL is rejected by the avatar download policy (https-only, no IP literal, no explicit port)",
    );
});

test("[WA-13] device echo on a member line appends the outbound bubble and preview without unread @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    const seedText = `wa13 customer ${world.suffix}`;
    await world.inbound("w3", contact, { text: seedText });
    const conversation = await waitForConversation(world, contact, "w3");
    const listContext = await operator.newContext();
    await openInbox(listContext);
    await expect(listContext.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(seedText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect
        .poll(() => rowUnreadCount(listContext, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
    const echoText = `wa13 device echo ${world.suffix}`;

    await world.inbound("w3", contact, { fromMe: true, text: echoText });

    await expect(operator.ui.messageItem(echoText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.messageItem(echoText)).toHaveCount(1);
    await expect(
        operator.ui.messageItem(echoText).locator(".poph-conv-msg__author"),
    ).toHaveText(t("conversation.authorDevice"), { timeout: LIVE_TIMEOUT });
    await expect(operator.ui.incomingBubbles()).toHaveCount(1, { timeout: LIVE_TIMEOUT });
    await expect(listContext.ui.rowPreview(contact.name)).toContainText(
        `${t("conversation.authorDevice")}: ${echoText}`,
        { timeout: LIVE_TIMEOUT },
    );
    await expect
        .poll(() => rowUnreadCount(listContext, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
});

test("[WA-14] connection update changes no inbox element and a reaction shows the disconnected error @reactivity", async ({
    world,
    actors,
}) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    const text = `wa14 customer ${world.suffix}`;
    await world.inbound("w1", contact, { text });
    const conversation = await waitForConversation(world, contact, "w1");
    await settleAgentReply(world, conversation.id);
    const recorder = await operator.createRecorder();
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(text)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.agentBubbles().first()).toBeVisible({ timeout: LIVE_TIMEOUT });
    const baseline = await recorder.waitFor(
        "read.updated",
        (event) =>
            event.conversation_id === conversation.id && event.payload.actor_id === operator.actorId,
        LIVE_TIMEOUT,
    );
    const rowPreviewBefore = await operator.ui.rowPreview(contact.name).textContent();
    const headerTitleBefore = await operator.ui.headerTitle().textContent();

    await world.connectionUpdate("w1", "disconnected");
    await recorder.noEvent(() => true, 1_200, { sinceSeq: baseline.seq });

    expect(await operator.ui.rowPreview(contact.name).textContent()).toBe(rowPreviewBefore);
    expect(await operator.ui.headerTitle().textContent()).toBe(headerTitleBefore);
    await expect(operator.ui.rows()).toHaveCount(1);
    await expect(operator.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: LIVE_TIMEOUT });
    await operator.ui.openReactions(text);
    await expect(operator.ui.quickReactions()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await operator.ui.chooseQuickReaction("👍");

    await expect(operator.page.getByText(t("conversation.reactions.errorDisconnected"))).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
});

test("[WA-15] burst of inbound texts renders every bubble in order and counts unread @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const operator = actors.a;
    const observer = actors.b;
    const setupText = `wa15 setup ${world.suffix}`;
    await world.inbound("w2", contact, { text: setupText });
    const conversation = await waitForConversation(world, contact, "w2");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(setupText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await openInbox(observer);
    await expect(observer.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await world.actions.read("b", conversation.id);
    await expect
        .poll(() => rowUnreadCount(observer, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
    const recorder = await observer.createRecorder();
    const burst = [1, 2, 3, 4, 5].map((index) => `wa15 burst ${index} ${world.suffix}`);

    for (const text of burst) {
        await world.inbound("w2", contact, { text });
    }

    const expected = [setupText, ...burst];
    await expect
        .poll(
            async () =>
                operator.ui
                    .incomingBubbles()
                    .locator(".poph-conv-msg__text")
                    .allTextContents(),
            { timeout: LIVE_TIMEOUT },
        )
        .toEqual(expected);
    for (const text of burst) {
        await expect(operator.ui.messageItem(text)).toHaveCount(1);
    }
    await expect
        .poll(() => rowUnreadCount(observer, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(5);
    await expect(observer.ui.rowPreview(contact.name)).toContainText(burst[4] ?? "", {
        timeout: LIVE_TIMEOUT,
    });
    await expect
        .poll(
            () =>
                recorder.events.filter(
                    (event) =>
                        event.kind === "message.created" &&
                        event.conversation_id === conversation.id &&
                        event.payload.direction === "in",
                ).length,
            { timeout: LIVE_TIMEOUT },
        )
        .toBeGreaterThanOrEqual(6);
});

test("[WA-16] operator outside the department receives no event and no row for an inbound conversation @reactivity", async ({
    world,
    actors,
}) => {
    const outsider = actors.c;
    const contact = world.contact("c1");
    await openInbox(outsider);
    const recorder = await outsider.createRecorder();
    await expect(outsider.ui.rows()).toHaveCount(0);
    await expect(outsider.ui.scopeTabCount(t("inbox.presetAllShort"))).toHaveText("0");
    await expect(outsider.ui.shellInboxCount()).toHaveCount(0);
    const text = `wa16 in department one ${world.suffix}`;

    await world.inbound("w2", contact, { text });

    const conversation = await waitForConversation(world, contact, "w2");
    await expect
        .poll(
            async () => {
                const page = await world.actions.conversations("m");
                return page.items.some((item) => item.id === conversation.id);
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(true);
    await recorder.noEvent(
        (event) => event.conversation_id === conversation.id,
        1_000,
    );
    await expect(outsider.ui.rows()).toHaveCount(0);
    await expect(outsider.ui.row(contact.name)).toHaveCount(0);
    await expect(outsider.ui.scopeTabCount(t("inbox.presetAllShort"))).toHaveText("0");
    await expect(outsider.ui.shellInboxCount()).toHaveCount(0);
    await expect(outsider.ui.shellDepartmentCount(world.departments.d2.name)).toHaveCount(0);
});

test("[WA-17] inbound on a member-owned line appears in the owner Comigo list, count and title only for the owner @reactivity", async ({
    world,
    actors,
}) => {
    const owner = actors.a;
    const outsider = actors.b;
    const contact = world.contact("c1");
    await openInbox(owner);
    await owner.ui.tabMine().click();
    await expect(owner.ui.rows()).toHaveCount(0);
    await expect(owner.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0");
    await openInbox(outsider);
    const recorder = await outsider.createRecorder();
    await expect(outsider.ui.rows()).toHaveCount(0);
    const text = `wa17 member line ${world.suffix}`;

    await world.inbound("w3", contact, { text });

    const conversation = await waitForConversation(world, contact, "w3");
    await expect(owner.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(owner.ui.rowName(contact.name)).toHaveText(contact.name);
    await expect(owner.ui.rowPreview(contact.name)).toContainText(text);
    await expect(owner.ui.rowMemberLine(contact.name)).toContainText(
        t("inbox.memberWhatsapp", { name: owner.name }),
        { timeout: LIVE_TIMEOUT },
    );
    await expect(owner.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: LIVE_TIMEOUT,
    });
    await expect
        .poll(() => owner.ui.documentTitle(), { timeout: LIVE_TIMEOUT })
        .toMatch(/^\(1\) /);
    await recorder.noEvent(
        (event) => event.conversation_id === conversation.id,
        1_000,
    );
    await expect(outsider.ui.rows()).toHaveCount(0);
    await expect(outsider.ui.row(contact.name)).toHaveCount(0);
    await expect(outsider.ui.shellInboxCount()).toHaveCount(0);
});

test("[WA-18] inbound on the second number shows the via-number badge and the panel contact number @reactivity", async ({
    world,
    actors,
}) => {
    const manager = actors.m;
    const contact = world.contact("c1");
    const viaText = t("inbox.viaNumber", {
        phone: world.integrations.w2.numberFormatted,
    });
    await openInbox(manager);
    const text = `wa18 second number ${world.suffix}`;

    await world.inbound("w2", contact, { text });

    await expect(manager.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(manager.ui.rowViaNumber(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(manager.ui.rowViaNumber(contact.name)).toHaveText(viaText, {
        timeout: LIVE_TIMEOUT,
    });
    await manager.ui.row(contact.name).getByRole("link").click();
    await expect(manager.ui.headerTitle()).toHaveText(contact.name, { timeout: LIVE_TIMEOUT });
    await expect(manager.ui.panelContactChannel()).toContainText(viaText, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(manager.ui.panelContactPeer()).toHaveText(contact.phoneFormatted, {
        timeout: LIVE_TIMEOUT,
    });
});

test("[WA-19] phone message on a company AI line shows the device bubble and paused strip, then handback resumes the AI @reactivity @matrix-off", async ({
    world,
    actors,
}, testInfo) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    const customerText = `wa19 customer ${world.suffix}`;
    await world.inbound("w1", contact, { text: customerText });
    const conversation = await waitForConversation(world, contact, "w1");
    await settleAgentReply(world, conversation.id);
    const listContext = await operator.newContext();
    await openInbox(listContext);
    await expect(listContext.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(customerText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.agentBubbles().first()).toBeVisible({ timeout: LIVE_TIMEOUT });
    const repliesBefore = await agentReplyCount(world, conversation.id);
    expect(repliesBefore).toBeGreaterThan(0);

    const phoneText = `wa19 phone ${world.suffix}`;
    await world.inbound("w1", contact, { fromMe: true, text: phoneText });

    await expect(operator.ui.messageItem(phoneText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.messageItem(phoneText)).toHaveCount(1);
    await expect(
        operator.ui.messageItem(phoneText).locator(".poph-conv-msg__author"),
    ).toHaveText(t("conversation.authorDevice"), { timeout: LIVE_TIMEOUT });
    await expect(listContext.ui.rowPreview(contact.name)).toContainText(
        `${t("conversation.authorDevice")}: ${phoneText}`,
        { timeout: LIVE_TIMEOUT },
    );
    await expect
        .poll(() => rowUnreadCount(listContext, contact.name), { timeout: LIVE_TIMEOUT })
        .toBe(0);
    await expect(operator.ui.controlStripTitle()).toHaveText(t("conversation.stripDeviceTitle"), {
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.controlStripText()).toContainText(
        t("conversation.stripHumanBody", { agent: world.integrations.w1.agentName ?? "" }),
        { timeout: LIVE_TIMEOUT },
    );
    await expect(operator.ui.controlStripBadge()).toHaveText(t("conversation.stripHumanBadge"), {
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.takeOverNowButton()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.handBackToAiButton()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await attachDeviceStateScreenshot(
        operator,
        conversation.id,
        phoneText,
        t("conversation.stripDeviceTitle"),
        testInfo,
        "wa19-device-strip.png",
    );

    const nextCustomerText = `wa19 customer again ${world.suffix}`;
    await world.inbound("w1", contact, { text: nextCustomerText });
    await expect(operator.ui.messageItem(nextCustomerText)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(operator.ui.controlStripTitle()).toHaveText(t("conversation.stripQueuedTitle"), {
        timeout: LIVE_TIMEOUT,
    });
    await operator.page.waitForTimeout(1_500);
    await expect
        .poll(() => agentReplyCount(world, conversation.id), { timeout: LIVE_TIMEOUT })
        .toBe(repliesBefore);

    await operator.page.getByRole("button", { name: t("conversation.moreActions") }).click();
    await operator.page.getByRole("menuitem", { name: t("conversation.handback") }).click();
    await expect(operator.ui.handbackConfirmDialog()).toBeVisible({ timeout: LIVE_TIMEOUT });
    await operator.ui.handbackConfirmButton().click();
    await expect(operator.ui.controlStripWithOwner("ai")).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });

    const resumedText = `wa19 after handback ${world.suffix}`;
    await world.inbound("w1", contact, { text: resumedText });
    await expect
        .poll(() => agentReplyCount(world, conversation.id), { timeout: LIVE_TIMEOUT })
        .toBe(repliesBefore + 1);
});

test("[WA-20] phone message on a personal line shows the device bubble and preview without handback @reactivity @matrix-off", async ({
    world,
    actors,
}, testInfo) => {
    const operator = actors.a;
    const contact = world.contact("c1");
    const customerText = `wa20 customer ${world.suffix}`;
    await world.inbound("w3", contact, { text: customerText });
    const conversation = await waitForConversation(world, contact, "w3");
    await operator.gotoConversation(conversation.id);
    await expect(operator.ui.messageItem(customerText)).toBeVisible({ timeout: LIVE_TIMEOUT });

    const phoneText = `wa20 phone ${world.suffix}`;
    await world.inbound("w3", contact, { fromMe: true, text: phoneText });

    await expect(operator.ui.messageItem(phoneText)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(operator.ui.messageItem(phoneText)).toHaveCount(1);
    await expect(
        operator.ui.messageItem(phoneText).locator(".poph-conv-msg__author"),
    ).toHaveText(t("conversation.authorDevice"), { timeout: LIVE_TIMEOUT });
    await expect
        .poll(
            async () => {
                const record = await world.actions.conversation("m", conversation.id);
                const last = record["last_message"] as { origin?: string; text?: string } | null;
                return last?.origin === "device" && last?.text === phoneText;
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(true);
    await expect
        .poll(
            async () => {
                const record = await world.actions.conversation("m", conversation.id);
                return record["unread"] ?? 0;
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(0);
    await expect(operator.ui.handBackToAiButton()).toHaveCount(0);
    await operator.page.getByRole("button", { name: t("conversation.moreActions") }).click();
    await expect(
        operator.page.getByRole("menuitem", { name: t("conversation.handback") }),
    ).toHaveCount(0);
    await operator.page.keyboard.press("Escape");
    await expect(operator.ui.controlStripTitle()).toHaveText(t("conversation.stripHumanTitle"), {
        timeout: LIVE_TIMEOUT,
    });
    await attachDeviceStateScreenshot(
        operator,
        conversation.id,
        phoneText,
        t("conversation.stripHumanTitle"),
        testInfo,
        "wa20-device-bubble.png",
    );
});
