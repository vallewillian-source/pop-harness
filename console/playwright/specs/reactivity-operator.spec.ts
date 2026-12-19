import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { expect, test, type ReactivityActorSession } from "../fixtures/reactivity";
import type { ReactivityContact, ReactivityWorld } from "../harness/reactivity-seed";
import type { SseRecorder } from "../harness/sse-recorder";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PNG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.png"));
const FIVE_SECONDS = 5_000;
const LOAD_TIMEOUT = 30_000;

interface SeededConversation {
    contact: ReactivityContact;
    conversationId: string;
    text: string;
}

interface RecorderEntry {
    name: string;
    recorder: SseRecorder;
    since?: number;
}

interface ActiveRecorder {
    recorder: SseRecorder;
    baseline: number;
}

function settle(ms = 600): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

function personLabel(actorId: string): string {
    return actorId.startsWith("user:") ? actorId.slice(5) : actorId;
}

async function recorderEvidence(entries: RecorderEntry[]): Promise<string> {
    const parts: string[] = [];
    for (const entry of entries) {
        const since = entry.since ?? -1;
        const captured = entry.recorder.events
            .filter((event) => event.seq > since)
            .map((event) => `${event.seq}:${event.kind}:${event.conversation_id ?? "-"}`)
            .join(",");
        parts.push(`${entry.name}=${captured === "" ? "none" : captured}`);
    }
    return parts.join(" ");
}

async function startRecorder(session: ReactivityActorSession): Promise<ActiveRecorder> {
    const recorder = await session.createRecorder();
    let last = recorder.lastEventId ?? 0;
    let stable = 0;
    for (let attempt = 0; attempt < 30; attempt += 1) {
        await settle(150);
        const current = recorder.lastEventId ?? 0;
        if (current === last && current > 0) {
            stable += 1;
            if (stable >= 2) {
                break;
            }
        } else {
            stable = 0;
            last = current;
        }
    }
    return { recorder, baseline: recorder.lastEventId ?? 0 };
}

async function withRecorderEvidence<T>(entries: RecorderEntry[], run: () => Promise<T>): Promise<T> {
    try {
        return await run();
    } catch (error) {
        const evidence = await recorderEvidence(entries);
        const message = error instanceof Error ? error.message : String(error);
        throw new Error(`${message}\nrecorder evidence: ${evidence}`);
    }
}

async function seedAiConversation(
    world: ReactivityWorld,
    contactKey: string,
    text: string,
): Promise<SeededConversation> {
    const contact = world.contact(contactKey);
    await world.inbound("w1", contact, { text });
    let conversationId = "";
    await expect
        .poll(
            async () => {
                const found = await world.findConversation(contact, { line: "w1" });
                conversationId = found?.id ?? "";
                return conversationId;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("m", conversationId);
                return items.some((item) => item.direction === "out" && item.origin === "agent");
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    await settle(300);
    return { contact, conversationId, text };
}

async function closeViaApi(
    world: ReactivityWorld,
    actorKey: "a" | "b" | "m",
    conversationId: string,
): Promise<void> {
    await world.actions.close(actorKey, conversationId);
}

async function waitListReady(session: ReactivityActorSession): Promise<void> {
    await expect(session.ui.listRegion()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect
        .poll(
            async () => {
                const region = session.ui.listRegion();
                const skeleton = await region.locator(".poph-inbox-skeleton").count();
                const content = await region
                    .locator(
                        "ul.poph-inbox-list, .poph-inbox-listwrap, .poph-list-empty, .poph-inbox-state",
                    )
                    .count();
                return skeleton === 0 && content > 0;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
}

async function openInbox(session: ReactivityActorSession): Promise<void> {
    await session.gotoInbox();
    await waitListReady(session);
}

async function selectScope(session: ReactivityActorSession, label: string): Promise<void> {
    const tab = session.ui.scopeTab(label);
    await tab.click();
    await expect(tab).toHaveAttribute("aria-selected", "true", { timeout: 15_000 });
    await waitListReady(session);
}

async function openConversation(
    session: ReactivityActorSession,
    conversationId: string,
    contactName: string,
): Promise<void> {
    await session.gotoConversation(conversationId);
    await expect(session.ui.conversationRegion()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(session.ui.headerTitle()).toHaveText(contactName, { timeout: LOAD_TIMEOUT });
    await expect(session.ui.messages().first()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(session.ui.panelOwnerCard()).toBeVisible({ timeout: LOAD_TIMEOUT });
}

async function waitForOption(select: Locator, value: string): Promise<void> {
    await expect
        .poll(
            async () => {
                return await select.locator("option").evaluateAll(
                    (options, expected) =>
                        options.some((option) => (option as HTMLOptionElement).value === expected),
                    value,
                );
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
}

async function reactionEnabled(session: ReactivityActorSession, text: string): Promise<boolean> {
    const trigger = session.ui.reactTrigger(text);
    if ((await trigger.count()) === 0) {
        return false;
    }
    const disabled = await trigger.first().getAttribute("aria-disabled");
    const canReact = await trigger.first().getAttribute("data-can-react");
    return disabled !== "true" && canReact === "true";
}

async function reactionHidden(session: ReactivityActorSession, text: string): Promise<boolean> {
    const trigger = session.ui.reactTrigger(text);
    if ((await trigger.count()) === 0) {
        return true;
    }
    const disabled = await trigger.first().getAttribute("aria-disabled");
    const canReact = await trigger.first().getAttribute("data-can-react");
    return disabled === "true" || canReact !== "true";
}

async function clickTakeover(session: ReactivityActorSession): Promise<void> {
    await session.page.evaluate(() => {
        const button = document.querySelector<HTMLButtonElement>(
            ".poph-conv-strip--ai .poph-conv-strip__cta",
        );
        button?.click();
    });
}

test("[HU-01] operator reply stays one bubble and switches the peer view to human handling @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Customer question ${world.suffix}`);
    const reply = `Human reply ${world.suffix}`;
    const aSecond = await actors.a.newContext();
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(aSecond, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await openInbox(actors.m);
    await expect(actors.b.ui.takeOverNowButton()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await actors.a.ui.sendMessage(reply);
    await expect(actors.a.ui.messageItem(reply)).toHaveCount(1, { timeout: FIVE_SECONDS });
    await expect(aSecond.ui.messageItem(reply)).toHaveCount(1, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.messageItem(reply)).toHaveCount(1, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.controlStripWithOwner("human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.controlStripBadge()).toHaveText(
        t("conversation.stripHumanBadge"),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.takeOverNowButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.handBackToAiButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.m.ui.rowPreview(seeded.contact.name)).toContainText(reply, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.rowAuthor(seeded.contact.name)).toContainText(actors.a.name, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.rowOwnerBadge(seeded.contact.name, "human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.rowLink(seeded.contact.name)).toHaveAttribute(
        "aria-description",
        new RegExp(t("inbox.ownerHumanLineFallback")),
        { timeout: FIVE_SECONDS },
    );
    await settle(700);
    await expect(actors.a.ui.messageItem(reply)).toHaveCount(1);
    await expect(aSecond.ui.messageItem(reply)).toHaveCount(1);
    await expect(actors.b.ui.messageItem(reply)).toHaveCount(1);
});

test("[HU-02] operator image attachment appears live in the peer view and panel attachments @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Customer asks for photo ${world.suffix}`);
    const caption = `Attached photo ${world.suffix}`;
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await actors.a.ui.composerInput().fill(caption);
    await actors.a.ui.composerFileInput().setInputFiles({
        name: "tiny.png",
        mimeType: "image/png",
        buffer: PNG_BYTES,
    });
    await expect(actors.a.ui.composerForm().getByText("tiny.png")).toBeVisible({
        timeout: 15_000,
    });
    await actors.a.ui.composerSendButton().click();
    await expect(actors.b.ui.bubbleFileName(caption, "tiny.png")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.panelAttachment("tiny.png")).toBeVisible({ timeout: FIVE_SECONDS });
});

test("[HU-03] operator sends to a closed conversation and reopens it live for peer and manager @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Closed customer ${world.suffix}`);
    await closeViaApi(world, "a", seeded.conversationId);
    const reply = `Reopening reply ${world.suffix}`;
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await openInbox(actors.m);
    await selectScope(actors.m, t("inbox.presetClosedShort"));
    await expect(actors.m.ui.row(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("1");
    await expect(actors.b.ui.controlStripWithOwner("closed")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(actors.b.ui.composerInput()).toBeEnabled({ timeout: LOAD_TIMEOUT });
    await actors.a.ui.sendMessage(reply);
    await expect(actors.b.ui.messageItem(reply)).toHaveCount(1, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.controlStripWithOwner("human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.controlStripBadge()).toHaveText(
        t("conversation.stripHumanBadge"),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.handBackToAiButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.takeOverNowButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.composerInput()).toBeEnabled({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelCloseButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelReopenButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.row(seeded.contact.name)).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("0", {
        timeout: FIVE_SECONDS,
    });
});

test("[HU-04] operator takeover updates peer list, view, panel and the operator other context @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Takeover customer ${world.suffix}`);
    const aSecond = await actors.a.newContext();
    await openInbox(aSecond);
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0", {
        timeout: LOAD_TIMEOUT,
    });
    await openInbox(actors.b);
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "ai")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.b.ui.panelAssigneeSelect()).toHaveValue("", { timeout: LOAD_TIMEOUT });
    await actors.a.ui.takeOverNowButton().click();
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "ai")).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.rowLink(seeded.contact.name)).toHaveAttribute(
        "aria-description",
        new RegExp(t("inbox.ownerHumanLineFallback")),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.section("active").locator("li.poph-conv-item")).toHaveCount(1, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.controlStripWithOwner("human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.takeOverNowButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.handBackToAiButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(
        actors.b.ui.headerTag(new RegExp(world.departments.d1.name, "i")),
    ).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelOwnerValue()).toHaveText(actors.a.sub, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.panelOwnerStatus()).toHaveText(
        t("conversation.ownerHumanStatus"),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.panelAssigneeSelect()).toHaveValue(actors.a.actorId, {
        timeout: FIVE_SECONDS,
    });
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: FIVE_SECONDS,
    });
});

test("[HU-05] operator hands back to AI and the peer list, view and panel revert live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Handback customer ${world.suffix}`);
    await world.actions.assume("a", seeded.conversationId);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("m", seeded.conversationId);
            return detail.assignee_id;
        }, { timeout: LOAD_TIMEOUT })
        .toBe(actors.a.actorId);
    const aSecond = await actors.a.newContext();
    await openInbox(aSecond);
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: LOAD_TIMEOUT,
    });
    await openInbox(actors.b);
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "human")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.controlStripWithOwner("human")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await actors.a.ui.handBackToAiButton().click();
    await expect(actors.a.ui.handbackConfirmDialog()).toBeVisible({ timeout: 15_000 });
    await actors.a.ui.handbackConfirmButton().click();
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "ai")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.rowOwnerBadge(seeded.contact.name, "human")).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.controlStripWithOwner("ai")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.takeOverNowButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.handBackToAiButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelOwnerValue()).toHaveText(
        world.integrations.w1.agentName ?? "",
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.panelOwnerStatus()).toHaveText(t("conversation.ownerAiStatus"), {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.panelAssigneeSelect()).toHaveValue("", { timeout: FIVE_SECONDS });
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0", {
        timeout: FIVE_SECONDS,
    });
});

test("[HU-06] manager assigns an unassigned conversation to an operator and both sides update live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Assign customer ${world.suffix}`);
    await openInbox(actors.b);
    await selectScope(actors.b, t("inbox.presetMineShort"));
    await expect(actors.b.ui.listRegion().getByText(t("inbox.emptyTitle"))).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0");
    await expect
        .poll(async () => (await actors.b.ui.documentTitle()).startsWith("("), {
            timeout: LOAD_TIMEOUT,
        })
        .toBe(false);
    await openInbox(actors.a);
    await expect(actors.a.ui.rowOwnerBadge(seeded.contact.name, "ai")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.m, seeded.conversationId, seeded.contact.name);
    await expect(actors.m.ui.panelAssigneeSelect()).toHaveValue("", { timeout: LOAD_TIMEOUT });
    await waitForOption(actors.m.ui.panelAssigneeSelect(), actors.b.actorId);
    await actors.m.ui.panelAssigneeSelect().selectOption(actors.b.actorId);
    await expect(actors.b.ui.row(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: FIVE_SECONDS,
    });
    await expect
        .poll(async () => (await actors.b.ui.documentTitle()).startsWith("(1) "), {
            timeout: FIVE_SECONDS,
        })
        .toBe(true);
    await expect(actors.a.ui.rowOwnerBadge(seeded.contact.name, "human")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.panelAssigneeSelect()).toHaveValue(actors.b.actorId, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.panelOwnerValue()).toHaveText(actors.b.sub, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.panelOwnerStatus()).toHaveText(
        t("conversation.ownerHumanStatus"),
        { timeout: FIVE_SECONDS },
    );
});

test("[HU-07] manager releases an assigned conversation back to the queue live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Release customer ${world.suffix}`);
    await world.actions.assume("b", seeded.conversationId);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("m", seeded.conversationId);
            return detail.assignee_id;
        }, { timeout: LOAD_TIMEOUT })
        .toBe(actors.b.actorId);
    await openInbox(actors.b);
    await selectScope(actors.b, t("inbox.presetMineShort"));
    await expect(actors.b.ui.row(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1", {
        timeout: LOAD_TIMEOUT,
    });
    await expect
        .poll(async () => (await actors.b.ui.documentTitle()).startsWith("(1) "), {
            timeout: LOAD_TIMEOUT,
        })
        .toBe(true);
    await openInbox(actors.a);
    await expect(actors.a.ui.rowOwnerBadge(seeded.contact.name, "human")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.m, seeded.conversationId, seeded.contact.name);
    await expect(actors.m.ui.controlStripWithOwner("human")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(actors.m.ui.panelAssigneeSelect()).toHaveValue(actors.b.actorId, {
        timeout: LOAD_TIMEOUT,
    });
    await waitForOption(actors.m.ui.panelAssigneeSelect(), "");
    await actors.m.ui.panelAssigneeSelect().selectOption("");
    await expect(actors.b.ui.row(seeded.contact.name)).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0", {
        timeout: FIVE_SECONDS,
    });
    await expect
        .poll(async () => (await actors.b.ui.documentTitle()).startsWith("("), {
            timeout: FIVE_SECONDS,
        })
        .toBe(false);
    await expect(actors.a.ui.row(seeded.contact.name)).toHaveClass(/poph-conv-item--queue/, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.a.ui.rowWait(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.a.ui.rowWait(seeded.contact.name)).toHaveText(/\d+ min/, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.controlStripWithOwner("queue")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.controlStripBadge()).toHaveText(t("conversation.stripQueuedBadge"), {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.m.ui.takeOverNowButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.m.ui.panelAssigneeSelect()).toHaveValue("", { timeout: FIVE_SECONDS });
});

test("[HU-08] manager transfers an assigned conversation to another department and every viewer updates live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Transfer customer ${world.suffix}`);
    await world.actions.assume("b", seeded.conversationId);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("m", seeded.conversationId);
            return detail.assignee_id;
        }, { timeout: LOAD_TIMEOUT })
        .toBe(actors.b.actorId);
    const d1 = world.departments.d1;
    const d2 = world.departments.d2;
    await openInbox(actors.b);
    await selectScope(actors.b, t("inbox.presetMineShort"));
    await expect(actors.b.ui.row(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("1");
    await openInbox(actors.c);
    await expect(actors.c.ui.listRegion().getByText(t("inbox.welcomeTitle"))).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await expect(actors.a.ui.panelDepartmentSelect()).toHaveValue(d1.id, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(actors.a.ui.panelAssigneeSelect()).toHaveValue(actors.b.actorId, {
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.m, seeded.conversationId, seeded.contact.name);
    await waitForOption(actors.m.ui.panelDepartmentSelect(), d2.id);
    await expect(actors.m.ui.panelDepartmentSelect()).toHaveValue(d1.id, {
        timeout: LOAD_TIMEOUT,
    });
    const bRecorder = await startRecorder(actors.b);
    const aRecorder = await startRecorder(actors.a);
    const cRecorder = await startRecorder(actors.c);
    await actors.m.ui.panelDepartmentSelect().selectOption(d2.id);
    await expect(actors.c.ui.row(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.c.ui.row(seeded.contact.name)).toHaveClass(/poph-conv-item--queue/, {
        timeout: FIVE_SECONDS,
    });
    await withRecorderEvidence(
        [
            { name: "b", recorder: bRecorder.recorder, since: bRecorder.baseline },
            { name: "a", recorder: aRecorder.recorder, since: aRecorder.baseline },
            { name: "c", recorder: cRecorder.recorder, since: cRecorder.baseline },
        ],
        async () => {
            await expect(actors.b.ui.row(seeded.contact.name)).toHaveCount(0, {
                timeout: FIVE_SECONDS,
            });
            await expect(actors.b.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0", {
                timeout: FIVE_SECONDS,
            });
            await expect(actors.c.ui.row(seeded.contact.name)).toBeVisible({
                timeout: FIVE_SECONDS,
            });
            await expect(actors.c.ui.shellDepartmentCount(d2.name)).toHaveText("1", {
                timeout: FIVE_SECONDS,
            });
            const transferEvent = await aRecorder.recorder.waitFor(
                "conversation.updated",
                (event) =>
                    event.seq > aRecorder.baseline &&
                    event.conversation_id === seeded.conversationId &&
                    event.payload.status === "transferred" &&
                    event.payload.previous_target_department_id === d1.id,
                FIVE_SECONDS,
            );
            expect(transferEvent.kind).toBe("conversation.updated");
            await expect(actors.a.ui.accessDenied()).toBeVisible({
                timeout: FIVE_SECONDS,
            });
            await expect(actors.a.ui.shellDepartmentItem(d1.name)).toHaveCount(0, {
                timeout: FIVE_SECONDS,
            });
            await expect(actors.a.ui.shellDepartmentCount(d1.name)).toHaveCount(0, {
                timeout: FIVE_SECONDS,
            });
            await aRecorder.recorder.noEvent(
                (event) =>
                    event.conversation_id === seeded.conversationId &&
                    event.kind === "message.created",
                1_000,
                { sinceSeq: aRecorder.baseline },
            );
        },
    );
});

test("[HU-09] manager transfers an unassigned AI conversation to another department via UI and API @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Unassigned transfer ${world.suffix}`);
    const d1 = world.departments.d1;
    const d2 = world.departments.d2;
    await openInbox(actors.c);
    await expect(actors.c.ui.listRegion().getByText(t("inbox.welcomeTitle"))).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(actors.c.ui.shellDepartmentItem(d2.name)).toHaveCount(0);
    await openInbox(actors.a);
    await expect(actors.a.ui.shellDepartmentItem(d1.name)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await expect(actors.a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await openConversation(actors.m, seeded.conversationId, seeded.contact.name);
    await waitForOption(actors.m.ui.panelDepartmentSelect(), d2.id);
    await expect(actors.m.ui.panelDepartmentSelect()).toHaveValue(d1.id, {
        timeout: LOAD_TIMEOUT,
    });
    const cRecorder = await startRecorder(actors.c);
    const uiBaseline = cRecorder.baseline;
    await actors.m.ui.panelDepartmentSelect().selectOption(d2.id);
    const uiEvent = await withRecorderEvidence(
        [{ name: "c", recorder: cRecorder.recorder, since: uiBaseline }],
        () =>
            cRecorder.recorder.waitFor(
                "conversation.updated",
                (event) =>
                    event.seq > uiBaseline &&
                    event.conversation_id === seeded.conversationId &&
                    event.payload.status === "transferred",
                FIVE_SECONDS,
            ),
    );
    expect(uiEvent.payload.status).toBe("transferred");
    await expect(actors.c.ui.row(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.c.ui.row(seeded.contact.name)).toHaveClass(/poph-conv-item--queue/, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.c.ui.shellDepartmentCount(d2.name)).toHaveText("1", {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.a.ui.shellDepartmentItem(d1.name)).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.a.ui.accessDenied()).toBeVisible({ timeout: FIVE_SECONDS });
    const second = await seedAiConversation(world, "c2", `Api transfer ${world.suffix}`);
    await world.actions.transfer("m", second.conversationId, "d2");
    const apiBaseline = cRecorder.recorder.lastEventId ?? uiBaseline;
    const apiEvent = await cRecorder.recorder.waitFor(
        "conversation.updated",
        (event) =>
            event.seq > apiBaseline &&
            event.conversation_id === second.conversationId &&
            event.payload.status === "transferred",
        FIVE_SECONDS,
    );
    expect(apiEvent.payload.status).toBe("transferred");
    await expect(actors.c.ui.row(second.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.c.ui.row(second.contact.name)).toHaveClass(/poph-conv-item--queue/, {
        timeout: FIVE_SECONDS,
    });
});

test("[HU-10] operator closes an open conversation and closure reaches peer view, panel and manager list @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Close customer ${world.suffix}`);
    const customerText = seeded.text;
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.reactTrigger(customerText)).toHaveAttribute(
        "data-can-react",
        "true",
        { timeout: LOAD_TIMEOUT },
    );
    await openInbox(actors.m);
    await expect(actors.m.ui.row(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    const mClosed = await actors.m.newContext();
    await openInbox(mClosed);
    await selectScope(mClosed, t("inbox.presetClosedShort"));
    await expect(mClosed.ui.listRegion().getByText(t("inbox.emptyClosedTitle"))).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(mClosed.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("0");
    const aSecond = await actors.a.newContext();
    await openInbox(aSecond);
    await selectScope(aSecond, t("inbox.presetMineShort"));
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0");
    const bRecorder = await startRecorder(actors.b);
    await actors.a.ui.headerMoreButton().click();
    await actors.a.ui.headerMenuItem(t("conversation.close")).click();
    await expect(actors.a.ui.closeConfirmDialog()).toBeVisible({ timeout: 15_000 });
    await actors.a.ui.closeConfirmButton().click();
    await expect(actors.b.ui.controlStripWithOwner("closed")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.composerInput()).toBeEnabled({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.composerInput()).toHaveAttribute(
        "placeholder",
        t("conversation.composerReopenPlaceholder"),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.composerSendButton()).toContainText(
        t("conversation.sendAndReopen"),
        { timeout: FIVE_SECONDS },
    );
    await expect(actors.b.ui.composerHint()).toHaveText(t("conversation.composerReopenHint"), {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.panelReopenButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelCloseButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.row(seeded.contact.name)).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.closedTodayLink()).toContainText("1", { timeout: FIVE_SECONDS });
    await expect(mClosed.ui.row(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(mClosed.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("1", {
        timeout: FIVE_SECONDS,
    });
    await expect(aSecond.ui.scopeTabCount(t("inbox.presetMineShort"))).toHaveText("0", {
        timeout: FIVE_SECONDS,
    });
    await withRecorderEvidence(
        [{ name: "b", recorder: bRecorder.recorder, since: bRecorder.baseline }],
        async () => {
            await expect
                .poll(() => reactionHidden(actors.b, customerText), { timeout: FIVE_SECONDS })
                .toBe(true);
        },
    );
});

test("[HU-11] operator reopens a closed conversation and the peer view becomes interactive live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Reopen customer ${world.suffix}`);
    const customerText = seeded.text;
    await closeViaApi(world, "a", seeded.conversationId);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.controlStripWithOwner("closed")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect
        .poll(() => reactionHidden(actors.b, customerText), { timeout: LOAD_TIMEOUT })
        .toBe(true);
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await expect(actors.a.ui.headerReopenButton()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await openInbox(actors.m);
    await selectScope(actors.m, t("inbox.presetClosedShort"));
    await expect(actors.m.ui.row(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("1");
    const mAll = await actors.m.newContext();
    await openInbox(mAll);
    await expect(mAll.ui.row(seeded.contact.name)).toHaveCount(0);
    await expect(mAll.ui.closedTodayLink()).toContainText("1");
    const bRecorder = await startRecorder(actors.b);
    await actors.a.ui.headerReopenButton().click();
    await expect(actors.b.ui.controlStripWithOwner("ai")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.takeOverNowButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.handBackToAiButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.composerInput()).toBeEnabled({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelCloseButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.panelReopenButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.row(seeded.contact.name)).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("0", {
        timeout: FIVE_SECONDS,
    });
    await expect(mAll.ui.row(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(mAll.ui.rowOwnerBadge(seeded.contact.name, "ai")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await withRecorderEvidence(
        [{ name: "b", recorder: bRecorder.recorder, since: bRecorder.baseline }],
        async () => {
            await expect
                .poll(() => reactionEnabled(actors.b, customerText), { timeout: FIVE_SECONDS })
                .toBe(true);
        },
    );
});

test("[HU-12] mark as read clears the operator unread badge and shell counter without touching the peer @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Unread customer ${world.suffix}`);
    const aSecond = await actors.a.newContext();
    await openInbox(aSecond);
    await expect(aSecond.ui.rowUnread(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(aSecond.ui.shellInboxCount()).toHaveText("1", { timeout: LOAD_TIMEOUT });
    await openInbox(actors.b);
    await expect(actors.b.ui.rowUnread(seeded.contact.name)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.b.ui.shellInboxCount()).toHaveText("1", { timeout: LOAD_TIMEOUT });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await actors.a.ui.headerMoreButton().click();
    await actors.a.ui.headerMenuItem(t("conversation.markAsRead")).click();
    await expect(aSecond.ui.rowUnread(seeded.contact.name)).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(aSecond.ui.shellInboxCount()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.rowUnread(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.shellInboxCount()).toHaveText("1", { timeout: FIVE_SECONDS });
});

test("[HU-13] opening a conversation with unread messages clears the other context and shell live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Auto read customer ${world.suffix}`);
    const aSecond = await actors.a.newContext();
    await openInbox(actors.a);
    await openInbox(aSecond);
    await openInbox(actors.b);
    for (const session of [actors.a, aSecond, actors.b]) {
        await expect(session.ui.rowUnread(seeded.contact.name)).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expect(session.ui.shellInboxCount()).toHaveText("1", { timeout: LOAD_TIMEOUT });
    }
    await actors.a.ui.rowLink(seeded.contact.name).click();
    await expect(actors.a.ui.headerTitle()).toHaveText(seeded.contact.name, { timeout: 15_000 });
    await expect(aSecond.ui.rowUnread(seeded.contact.name)).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(aSecond.ui.shellInboxCount()).toHaveCount(0, { timeout: FIVE_SECONDS });
    await expect(actors.b.ui.rowUnread(seeded.contact.name)).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.shellInboxCount()).toHaveText("1", { timeout: FIVE_SECONDS });
});

test("[HU-14] operator reaction appears on the peer view and reaches the channel sink @reactivity", async ({
    world,
    actors,
    sink,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Reaction customer ${world.suffix}`);
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await actors.a.ui.openReactions(seeded.text);
    await expect(actors.a.ui.quickReactions()).toBeVisible({ timeout: 15_000 });
    await actors.a.ui.chooseQuickReaction("❤️");
    await expect(actors.b.ui.reactionPill(seeded.text, "❤️", 1)).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    const instance = world.integrations.w1.instance;
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.some(
                    (record) => record.kind === "sendReaction" && (record.reaction ?? "") === "❤️",
                );
            },
            { timeout: FIVE_SECONDS },
        )
        .toBe(true);
});

test("[HU-15] operator removes the reaction and the peer view loses the chip live @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Reaction removal ${world.suffix}`);
    const messages = await world.actions.messages("m", seeded.conversationId);
    const target = messages.find(
        (message) => message.direction === "in" && message.text === seeded.text,
    );
    if (target === undefined) {
        throw new Error("customer message was not found in the conversation");
    }
    await world.actions.react("a", seeded.conversationId, target.id, "❤️");
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.reactionPill(seeded.text, "❤️", 1)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await expect(actors.a.ui.anyReactionPill(seeded.text)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await actors.a.ui.anyReactionPill(seeded.text).click();
    const remove = actors.a.page.getByRole("button", {
        name: t("conversation.reactions.remove"),
    });
    await expect(remove).toBeVisible({ timeout: 15_000 });
    await remove.click();
    await expect(actors.b.ui.anyReactionPill(seeded.text)).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.reactionPill(seeded.text, "❤️", 1)).toHaveCount(0, {
        timeout: FIVE_SECONDS,
    });
});

test("[HU-16] concurrent takeovers converge both views on the winner without a stale takeover button @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Race customer ${world.suffix}`);
    await openConversation(actors.a, seeded.conversationId, seeded.contact.name);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.a.ui.takeOverNowButton()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(actors.b.ui.takeOverNowButton()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await Promise.all([clickTakeover(actors.a), clickTakeover(actors.b)]);
    let winner = "";
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("m", seeded.conversationId);
                winner = detail.assignee_id ?? "";
                return [actors.a.actorId, actors.b.actorId].includes(winner);
            },
            { timeout: FIVE_SECONDS },
        )
        .toBe(true);
    for (const session of [actors.a, actors.b]) {
        const ownerText = winner === session.actorId ? t("conversation.ownerYou") : personLabel(winner);
        await expect(session.ui.controlStripWithOwner("human")).toBeVisible({
            timeout: FIVE_SECONDS,
        });
        await expect(session.ui.takeOverNowButton()).toHaveCount(0, { timeout: FIVE_SECONDS });
        await expect(session.ui.panelOwnerValue()).toHaveText(ownerText, { timeout: FIVE_SECONDS });
        await expect(session.ui.panelOwnerStatus()).toHaveText(
            t("conversation.ownerHumanStatus"),
            { timeout: FIVE_SECONDS },
        );
    }
    await settle(600);
    for (const session of [actors.a, actors.b]) {
        const banners = await session.page.locator(".poph-conv-banner").count();
        expect(banners).toBeLessThanOrEqual(1);
    }
});

test("[HU-17] peer view shows the live close and survives a stale close confirmation @reactivity", async ({
    world,
    actors,
}) => {
    const seeded = await seedAiConversation(world, "c1", `Close race ${world.suffix}`);
    await openConversation(actors.b, seeded.conversationId, seeded.contact.name);
    await expect(actors.b.ui.takeOverNowButton()).toBeVisible({ timeout: LOAD_TIMEOUT });
    await actors.b.ui.headerMoreButton().click();
    await actors.b.ui.headerMenuItem(t("conversation.close")).click();
    await expect(actors.b.ui.closeConfirmDialog()).toBeVisible({ timeout: 15_000 });
    await closeViaApi(world, "a", seeded.conversationId);
    await expect(actors.b.ui.controlStripWithOwner("closed")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await actors.b.ui.closeConfirmButton().click();
    const dialog = actors.b.ui.closeConfirmDialog();
    await expect(dialog.getByRole("alert")).toContainText(t("conversation.actionFailed"), {
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.closeConfirmButton()).toBeEnabled({ timeout: FIVE_SECONDS });
    await dialog.getByRole("button", { name: t("conversation.cancelAction") }).click();
    await expect(dialog).toBeHidden({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.controlStripWithOwner("closed")).toBeVisible({
        timeout: FIVE_SECONDS,
    });
    await expect(actors.b.ui.panelReopenButton()).toBeVisible({ timeout: FIVE_SECONDS });
    await expect(actors.b.ui.composerInput()).toHaveAttribute(
        "placeholder",
        t("conversation.composerReopenPlaceholder"),
        { timeout: FIVE_SECONDS },
    );
});
