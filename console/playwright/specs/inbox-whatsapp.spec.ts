import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type E2eHarness, type E2eOrg, type SinkClient } from "../fixtures";
import {
    createAgent,
    createDepartment,
    createIntegration,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { InboxPage } from "../pages/inbox";
import { WhatsappConversationPage } from "../pages/inbox-whatsapp";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PNG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.png"));
const PDF_BYTES = readFileSync(join(ASSETS_DIR, "tiny.pdf"));
const OPERATOR_ACTOR = "user:usr_e2e_operator";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface SeededChannel {
    instance: string;
    jid: string;
    contactName: string;
}

async function listConversations(org: E2eOrg): Promise<Array<JsonRecord & { id: string }>> {
    const page = await org.api.request<{ items: Array<JsonRecord & { id: string }> }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?limit=200`,
        org.token,
    );
    return page.items;
}

async function seedWhatsAppChannel(
    org: E2eOrg,
    harness: E2eHarness,
    sink: SinkClient,
): Promise<SeededChannel> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Whatsapp Dept ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [OPERATOR_ACTOR]);
    const agent = await createAgent(org.api, org.token, org.id, {
        name: `Whatsapp Agent ${suffix}`,
        slug: `e2e-wa-${suffix}`,
        departmentId: department.id,
    });
    const instance = `e2e-wa-${suffix}`;
    const integration = await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const version = typeof integration.version === "number" ? integration.version : 1;
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/qrcode`,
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
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/state`,
                    org.token,
                );
                return state.connection_state;
            },
            { timeout: 60_000 },
        )
        .toBe("connected");
    const digits = randomUUID().replace(/\D/g, "").padEnd(11, "0").slice(0, 11);
    return {
        instance,
        jid: `55${digits}@s.whatsapp.net`,
        contactName: `Whatsapp Contact ${suffix}`,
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

async function sinkTextSeen(sink: SinkClient, instance: string, marker: string): Promise<boolean> {
    const outbound = await sink.outbound(instance);
    return outbound.some(
        (record) => record.kind === "sendText" && (record.text ?? "").includes(marker),
    );
}

async function expectSinkText(sink: SinkClient, instance: string, marker: string): Promise<void> {
    await expect
        .poll(() => sinkTextSeen(sink, instance, marker), { timeout: 30_000 })
        .toBe(true);
}

async function sinkReactionCount(
    sink: SinkClient,
    instance: string,
    emoji: string,
): Promise<number> {
    const outbound = await sink.outbound(instance);
    return outbound.filter(
        (record) => record.kind === "sendReaction" && (record.reaction ?? "") === emoji,
    ).length;
}

async function expectSinkMedia(
    sink: SinkClient,
    instance: string,
    fileName: string,
    caption?: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const outbound = await sink.outbound(instance);
                return outbound.some(
                    (record) =>
                        record.kind === "sendMedia" &&
                        record.fileName === fileName &&
                        (caption === undefined || record.caption === caption),
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
}

test("[INB-05b] customer text and image arrive live, operator takeover sends text, emoji and attachments @whatsapp-sink", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const beforeIds = new Set((await listConversations(org)).map((item) => item.id));

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const inbox = new InboxPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });

    const textMarker = `inb05b text ${suffix}`;
    await sink.inbound.text(seeded.instance, {
        id: `inb05b-text-${suffix}`,
        text: textMarker,
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    await inbox.expectPreviewVisible(textMarker, 30_000);
    const conversationId = await pollNewConversation(org, beforeIds);

    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(textMarker, 30_000);

    const captionMarker = `inb05b photo ${suffix}`;
    await sink.inbound.image(seeded.instance, {
        id: `inb05b-image-${suffix}`,
        jid: seeded.jid,
        mimetype: "image/png",
        fileName: "customer-photo.png",
        caption: captionMarker,
        bytes: PNG_BYTES,
    });
    await conversation.expectMessageVisible(captionMarker, 30_000);
    await expect(conversation.imagePreviewButton("customer-photo.png")).toBeVisible({
        timeout: 30_000,
    });
    await conversation.imagePreviewButton("customer-photo.png").click();
    await expect(conversation.imagePreviewDialog("customer-photo.png")).toBeVisible({
        timeout: 15_000,
    });
    await conversation.imagePreviewClose("customer-photo.png").click();
    await expect(conversation.imagePreviewDialog("customer-photo.png")).toBeHidden({
        timeout: 15_000,
    });

    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    const replyMarker = `inb05b reply ${suffix}`;
    await conversation.send(replyMarker);
    await conversation.expectMessageVisible(replyMarker, 30_000);
    await expectSinkText(sink, seeded.instance, replyMarker);

    await conversation.composer().fill("AB");
    await conversation.composer().press("ArrowLeft");
    await conversation.insertEmojiBySearch("handshake", "handshake");
    await expect
        .poll(() => conversation.composer().inputValue(), { timeout: 15_000 })
        .toBe("A🤝B");
    await conversation.sendButton().click();
    await conversation.expectMessageVisible("A🤝B", 30_000);
    await expectSinkText(sink, seeded.instance, "A🤝B");

    await conversation.openEmojiPicker();
    await expect(
        conversation.recentEmojiGroup().getByRole("button", { name: "handshake", exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    await conversation.emojiCloseButton().click();
    await expect(conversation.emojiSearch()).toBeHidden({ timeout: 15_000 });

    const caption = `inb05b files ${suffix}`;
    await conversation.composer().fill(caption);
    await conversation.fileInput().setInputFiles([
        { name: "tiny.png", mimeType: "image/png", buffer: PNG_BYTES },
        { name: "tiny.pdf", mimeType: "application/pdf", buffer: PDF_BYTES },
    ]);
    await expect(conversation.queueGroup().getByText("tiny.png")).toBeVisible({ timeout: 15_000 });
    await expect(conversation.queueGroup().getByText("tiny.pdf")).toBeVisible({ timeout: 15_000 });
    await conversation.sendButton().click();
    await expect(conversation.messageText("tiny.pdf")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.queueGroup()).toBeHidden({ timeout: 15_000 });
    await expectSinkMedia(sink, seeded.instance, "tiny.png", caption);
    await expectSinkMedia(sink, seeded.instance, "tiny.pdf");

    await expect(conversation.imagePreviewButton("tiny.png")).toBeVisible({ timeout: 30_000 });
    await conversation.imagePreviewButton("tiny.png").click();
    await expect(conversation.imagePreviewDialog("tiny.png")).toBeVisible({ timeout: 15_000 });
    await conversation.imagePreviewClose("tiny.png").click();
    await expect(conversation.imagePreviewDialog("tiny.png")).toBeHidden({ timeout: 15_000 });
});

test("[INB-07] operator reactions change and remove, own-message reaction, customer reaction updates the pill live @whatsapp-sink", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const beforeIds = new Set((await listConversations(org)).map((item) => item.id));

    const customerText = `inb07 customer ${suffix}`;
    const customerExternalId = `inb07-customer-${suffix}`;
    await sink.inbound.text(seeded.instance, {
        id: customerExternalId,
        text: customerText,
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    const conversationId = await pollNewConversation(org, beforeIds);

    const contextA = await loginAs("operator");
    const pageA = await contextA.newPage();
    const conversationA = new WhatsappConversationPage(pageA, harness.baseUrl);
    await conversationA.goto(org.id, conversationId);
    await conversationA.expectMessageVisible(customerText, 30_000);

    const contextB = await loginAs("operator");
    const pageB = await contextB.newPage();
    const conversationB = new WhatsappConversationPage(pageB, harness.baseUrl);
    await conversationB.goto(org.id, conversationId);
    await conversationB.expectMessageVisible(customerText, 30_000);

    await expect(conversationA.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversationA.takeOver();
    const ownText = `inb07 own ${suffix}`;
    await conversationA.send(ownText);
    await conversationA.expectMessageVisible(ownText, 30_000);
    await expectSinkText(sink, seeded.instance, ownText);
    await pageA.reload();
    await conversationA.expectMessageVisible(ownText, 30_000);
    await expect
        .poll(() => conversationA.reactTrigger(ownText).getAttribute("aria-disabled"), {
            timeout: 30_000,
        })
        .toBeNull();
    await expect(conversationA.messageItem(ownText)).toHaveClass(/poph-conv-msg--human/, {
        timeout: 15_000,
    });

    const thumbsBefore = await sinkReactionCount(sink, seeded.instance, "👍");
    await conversationA.openReactions(customerText);
    await conversationA.expectQuickBarInViewport();
    await conversationA.chooseQuickReaction("👍");
    await conversationA.expectPill(customerText, "👍", 1);
    await expect
        .poll(() => sinkReactionCount(sink, seeded.instance, "👍"), { timeout: 30_000 })
        .toBeGreaterThan(thumbsBefore);

    const thumbsBeforeOwn = await sinkReactionCount(sink, seeded.instance, "👍");
    await conversationA.openReactions(ownText);
    await conversationA.expectQuickBarInViewport();
    await conversationA.chooseQuickReaction("👍");
    await conversationA.expectPill(ownText, "👍", 1);
    await expect
        .poll(() => sinkReactionCount(sink, seeded.instance, "👍"), { timeout: 30_000 })
        .toBeGreaterThan(thumbsBeforeOwn);

    const heartBefore = await sinkReactionCount(sink, seeded.instance, "❤️");
    await conversationA.openReactions(customerText);
    await expect(conversationA.quickEmoji("👍")).toHaveAttribute("aria-pressed", "true", {
        timeout: 15_000,
    });
    await conversationA.chooseQuickReaction("❤️");
    await conversationA.expectPill(customerText, "❤️", 1);
    await expect
        .poll(() => sinkReactionCount(sink, seeded.instance, "❤️"), { timeout: 30_000 })
        .toBeGreaterThan(heartBefore);

    const emptyBefore = await sinkReactionCount(sink, seeded.instance, "");
    await conversationA.openReactions(customerText);
    await conversationA.chooseQuickReaction("❤️");
    await conversationA.expectNoPill(customerText);
    await expect
        .poll(() => sinkReactionCount(sink, seeded.instance, ""), { timeout: 30_000 })
        .toBeGreaterThan(emptyBefore);

    await sink.inbound.reaction(seeded.instance, {
        jid: seeded.jid,
        targetId: customerExternalId,
        targetFromMe: false,
        emoji: "😮",
        senderTimestampMs: Date.now(),
    });
    await conversationB.expectPill(customerText, "😮", 1);
    await conversationA.expectPill(customerText, "😮", 1);
});
