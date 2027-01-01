import { join } from "node:path";
import {
    expect,
    test,
    type ReactivityActorSession,
} from "../fixtures/reactivity";
import { e2eOutDir } from "../fixtures/bridge";
import { t } from "../fixtures/i18n";
import { connectLine } from "../fixtures/owners";
import type { E2eOrg } from "../fixtures";
import type {
    ConversationRecord,
    LineRef,
    ReactivityContact,
    ReactivityLine,
    ReactivityWorld,
} from "../harness/reactivity-seed";
import { InternalChatPage } from "../pages/internal-chat";

function projectOptions(testInfo: { project: { name: string } }): {
    viewport: { width: number; height: number };
    colorScheme: "light" | "dark";
} {
    const mobile = testInfo.project.name.startsWith("mobile");
    const dark = testInfo.project.name.endsWith("dark");
    return {
        viewport: mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 },
        colorScheme: dark ? "dark" : "light",
    };
}

async function projectSession(
    actor: ReactivityActorSession,
    testInfo: { project: { name: string } },
): Promise<ReactivityActorSession> {
    const options = projectOptions(testInfo);
    const session = await actor.newContext(options);
    await session.context.addInitScript((theme: string) => {
        try {
            localStorage.setItem("poph-console.theme", theme);
        } catch {
            return;
        }
    }, options.colorScheme);
    return session;
}

async function waitForLiveList(session: ReactivityActorSession): Promise<void> {
    await expect(session.ui.listRegion()).toBeVisible({ timeout: 30_000 });
    const live = session.ui.listRegion().locator(".poph-inbox-live");
    await expect(live).toHaveCount(1, { timeout: 30_000 });
    await expect(live).toHaveText(t("inbox.live"), { timeout: 30_000 });
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: LineRef,
): Promise<ConversationRecord> {
    let found: ConversationRecord | null = null;
    await expect
        .poll(
            async () => {
                found = await world.findConversation(contact, { line });
                return found?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    if (found === null) {
        throw new Error("conversation was not created by the inbound message");
    }
    return found;
}

async function rowIds(session: ReactivityActorSession): Promise<string[]> {
    return session.ui
        .rows()
        .evaluateAll((rows) => rows.map((row) => row.getAttribute("data-conversation-id") ?? ""));
}

async function captureScreenshot(
    session: ReactivityActorSession,
    testInfo: {
        project: { name: string };
        attach: (
            name: string,
            options: { body: Buffer; contentType: string },
        ) => Promise<unknown>;
    },
    name: string,
): Promise<string> {
    const file = join(e2eOutDir(), `pch-06-${testInfo.project.name}-${name}.png`);
    const body = await session.page.screenshot({ path: file });
    await testInfo.attach(`pch-06-${testInfo.project.name}-${name}.png`, {
        body,
        contentType: "image/png",
    });
    return file;
}

test(
    "[PCH-E2E-02] inbound on a personal line appears in Internas within 3 seconds and not in Atendimento @reactivity @matrix-off",
    async ({ world, actors }, testInfo) => {
        const session = await projectSession(actors.a, testInfo);
        await session.gotoInternal();
        await waitForLiveList(session);
        const contact = world.contact("c1");
        const text = `pch06-02 inbound ${world.suffix}`;
        await world.inbound("w3", contact, { text });
        const row = session.ui.row(contact.name);
        await expect(row).toBeVisible({ timeout: 3_000 });
        await expect(session.ui.rowPreview(contact.name)).toContainText(text);
        const conversation = await waitForConversation(world, contact, "w3");
        await session.gotoInbox();
        await expect(session.ui.listRegion()).toBeVisible({ timeout: 30_000 });
        const inboxLive = session.ui.listRegion().locator(".poph-inbox-live");
        await expect(inboxLive).toHaveCount(1, { timeout: 30_000 });
        await expect(inboxLive).toHaveText(t("inbox.live"), { timeout: 30_000 });
        await expect(session.ui.rowByConversationId(conversation.id)).toHaveCount(0);
        await expect(session.ui.row(contact.name)).toHaveCount(0);
    },
);

test(
    "[PCH-E2E-03] personal line opens with timeline composer and details at 1440, stacked at 390, and Back returns to Internas @reactivity @matrix-off",
    async ({ world, actors }, testInfo) => {
        const session = await projectSession(actors.a, testInfo);
        const contact = world.contact("c2");
        const text = `pch06-03 message ${world.suffix}`;
        await world.inbound("w3", contact, { text });
        const conversation = await waitForConversation(world, contact, "w3");
        await session.gotoInternal();
        await waitForLiveList(session);
        await expect(session.ui.rowByConversationId(conversation.id)).toBeVisible({
            timeout: 15_000,
        });
        await session.ui.rowByConversationId(conversation.id).locator("a").click();
        await expect
            .poll(() => new URL(session.page.url()).pathname, { timeout: 15_000 })
            .toBe(
                `/orgs/${world.orgs.x.id}/inbox/internal/line/${conversation.id}`,
            );
        await expect(
            session.ui
                .conversationRegion()
                .getByRole("heading", { level: 1, name: contact.name }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.messageItem(text)).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.composerInput()).toBeVisible();
        const internalLink = session.page.getByRole("link", {
            name: new RegExp(`^${t("shell.navInternal")}`),
        });
        await expect(internalLink).toHaveAttribute("aria-current", "page");
        await expect(
            session.page
                .locator(".poph-inbox-workspace__list")
                .locator("h1", { hasText: t("internal.pageTitle") }),
        ).toHaveCount(1);
        await expect(
            session.page.locator(
                `li.poph-conv-item[data-conversation-id="${conversation.id}"] a[aria-current="page"]`,
            ),
        ).toHaveCount(1);
        const workspace = session.page.locator(".poph-inbox-workspace");
        if (testInfo.project.name.startsWith("mobile")) {
            await expect(workspace).toHaveAttribute("data-layout", "stacked");
            await expect(session.ui.panel()).not.toBeVisible();
            const chat = new InternalChatPage(session.page, world.baseUrl);
            await expect(chat.backLink()).toHaveAttribute(
                "href",
                `/orgs/${world.orgs.x.id}/inbox/internal`,
            );
            await chat.backLink().click();
            await expect
                .poll(() => new URL(session.page.url()).pathname, { timeout: 15_000 })
                .toBe(`/orgs/${world.orgs.x.id}/inbox/internal`);
            await waitForLiveList(session);
        } else {
            await expect(workspace).toHaveAttribute("data-layout", "columns");
            await expect(session.ui.panel()).toBeVisible();
            await expect(session.ui.panel()).toContainText(t("conversation.rightTabDetails"));
        }
    },
);

test(
    "[PCH-E2E-04] the inbox conversation URL of a personal line redirects to the internal line route @reactivity @matrix-off",
    async ({ world, actors }, testInfo) => {
        const session = await projectSession(actors.a, testInfo);
        const contact = world.contact("c3");
        const text = `pch06-04 message ${world.suffix}`;
        await world.inbound("w3", contact, { text });
        const conversation = await waitForConversation(world, contact, "w3");
        await session.page.goto(
            `${world.baseUrl}/orgs/${encodeURIComponent(world.orgs.x.id)}/inbox/${encodeURIComponent(conversation.id)}`,
        );
        await expect
            .poll(() => new URL(session.page.url()).pathname, { timeout: 15_000 })
            .toBe(
                `/orgs/${world.orgs.x.id}/inbox/internal/line/${conversation.id}`,
            );
        await expect(
            session.ui
                .conversationRegion()
                .getByRole("heading", { level: 1, name: contact.name }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.messageItem(text)).toBeVisible({ timeout: 15_000 });
        await expect(
            session.page
                .locator(".poph-inbox-workspace__list")
                .locator("h1", { hasText: t("internal.pageTitle") }),
        ).toHaveCount(1);
        await expect(
            session.page.locator(
                `li.poph-conv-item[data-conversation-id="${conversation.id}"] a[aria-current="page"]`,
            ),
        ).toHaveCount(1);
    },
);

test(
    "[PCH-E2E-05] another operator does not see the personal row, and a manager sees only own lines and gets denied on another member line by URL @reactivity @matrix-off",
    async ({ world, actors, harness, api, sink }, testInfo) => {
        const ownerContact = world.contact("c4");
        const ownerText = `pch06-05 owner ${world.suffix}`;
        const otherOperator = await projectSession(actors.b, testInfo);
        await otherOperator.gotoInternal();
        await waitForLiveList(otherOperator);
        await world.inbound("w3", ownerContact, { text: ownerText });
        const ownerConversation = await waitForConversation(world, ownerContact, "w3");
        const owner = await projectSession(actors.a, testInfo);
        await owner.gotoInternal();
        await waitForLiveList(owner);
        await expect(owner.ui.rowByConversationId(ownerConversation.id)).toBeVisible({
            timeout: 15_000,
        });
        await otherOperator.page.waitForTimeout(1_000);
        await expect(otherOperator.ui.rowByConversationId(ownerConversation.id)).toHaveCount(0);
        await expect(otherOperator.ui.row(ownerContact.name)).toHaveCount(0);

        const managerOrg: E2eOrg = {
            id: world.orgs.x.id,
            name: world.orgs.x.name,
            slug: world.orgs.x.slug,
            tenant: world.orgs.x.tenant,
            token: harness.globalToken,
            api,
        };
        const connected = await connectLine(
            { baseUrl: harness.baseUrl, globalToken: harness.globalToken, api },
            managerOrg,
            sink,
            { label: "pch06-manager", ownerActorId: world.actors.m.actorId },
        );
        const managerLine: ReactivityLine = {
            key: "w3",
            integrationId: connected.integration.id,
            instance: connected.instance,
            number: connected.phone,
            numberFormatted: connected.phone,
            agentId: null,
            agentName: null,
            departmentId: null,
            departmentKey: null,
            ownerActorId: world.actors.m.actorId,
            ownerKey: "m",
            hasAssistant: false,
        };
        const managerContact = world.addContact(`Manager Personal Contact ${world.suffix}`);
        const managerText = `pch06-05 manager ${world.suffix}`;
        await world.inbound(managerLine, managerContact, { text: managerText });
        const managerConversation = await waitForConversation(
            world,
            managerContact,
            managerLine,
        );

        const manager = await projectSession(actors.m, testInfo);
        await manager.gotoInternal();
        await waitForLiveList(manager);
        await expect(manager.ui.rowByConversationId(managerConversation.id)).toBeVisible({
            timeout: 15_000,
        });
        await expect(manager.ui.rowByConversationId(ownerConversation.id)).toHaveCount(0);
        await expect(manager.ui.row(ownerContact.name)).toHaveCount(0);

        await manager.ui.rowByConversationId(managerConversation.id).locator("a").click();
        await expect
            .poll(() => new URL(manager.page.url()).pathname, { timeout: 15_000 })
            .toBe(
                `/orgs/${world.orgs.x.id}/inbox/internal/line/${managerConversation.id}`,
            );
        await expect(
            manager.ui
                .conversationRegion()
                .getByRole("heading", { level: 1, name: managerContact.name }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(manager.ui.messageItem(managerText)).toBeVisible({ timeout: 15_000 });
        await expect(manager.ui.composerInput()).toBeVisible();

        const chat = new InternalChatPage(manager.page, world.baseUrl);
        await chat.gotoPersonalLine(world.orgs.x.id, ownerConversation.id);
        await expect(manager.ui.accessDenied()).toBeVisible({ timeout: 15_000 });
        await expect(manager.ui.messageItem(ownerText)).toHaveCount(0);
        await expect(manager.ui.composerInput()).toHaveCount(0);
    },
);

test(
    "[PCH-E2E-06] a phone message on a personal line moves the row to the top with the device preview, keeps the owner and hides hand back @reactivity @matrix-off",
    async ({ world, actors }, testInfo) => {
        const session = await projectSession(actors.a, testInfo);
        const first = world.contact("c5");
        const second = world.contact("c6");
        await world.inbound("w3", first, { text: `pch06-06 first ${world.suffix}` });
        const firstConversation = await waitForConversation(world, first, "w3");
        await session.page.waitForTimeout(100);
        await world.inbound("w3", second, { text: `pch06-06 second ${world.suffix}` });
        const secondConversation = await waitForConversation(world, second, "w3");
        await session.gotoInternal();
        await waitForLiveList(session);
        await expect(session.ui.rowByConversationId(firstConversation.id)).toBeVisible({
            timeout: 15_000,
        });
        await expect(session.ui.rowByConversationId(secondConversation.id)).toBeVisible({
            timeout: 15_000,
        });
        await session.page.waitForTimeout(100);

        const phoneText = `pch06-06 phone ${world.suffix}`;
        await world.inbound("w3", first, { fromMe: true, text: phoneText });
        const row = session.ui.rowByConversationId(firstConversation.id);
        await expect(row.locator(".poph-conv-item__preview")).toContainText(
            t("conversation.authorDevice"),
            { timeout: 15_000 },
        );
        await expect(row.locator(".poph-conv-item__preview")).toContainText(phoneText, {
            timeout: 15_000,
        });
        await expect(row.locator(".poph-conv-item__author")).toHaveText(
            `${t("conversation.authorDevice")}:`,
        );
        await expect.poll(() => rowIds(session), { timeout: 15_000 }).toEqual([
            firstConversation.id,
            secondConversation.id,
        ]);
        await expect
            .poll(
                async () => {
                    const record = await session.api.conversation(firstConversation.id);
                    return typeof record.assignee_id === "string" ? record.assignee_id : null;
                },
                { timeout: 15_000 },
            )
            .toBe(world.actors.a.actorId);

        await row.locator("a").click();
        await expect
            .poll(() => new URL(session.page.url()).pathname, { timeout: 15_000 })
            .toBe(
                `/orgs/${world.orgs.x.id}/inbox/internal/line/${firstConversation.id}`,
            );
        await expect(
            session.ui
                .conversationRegion()
                .getByRole("heading", { level: 1, name: first.name }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.messageItem(phoneText)).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.handBackToAiButton()).toHaveCount(0);
        await session.page
            .getByRole("button", { name: t("conversation.moreActions") })
            .click();
        await expect(
            session.page.getByRole("menuitem", { name: t("conversation.handback") }),
        ).toHaveCount(0);
        await session.page.keyboard.press("Escape");
    },
);

test(
    "[PCH-E2E-CHECKPOINT] mixed Internas list and opened personal line screenshots @reactivity @matrix-off",
    async ({ world, actors }, testInfo) => {
        const session = await projectSession(actors.a, testInfo);
        await session.api.internalCreate(["b"]);
        const groupTitle = `PCH-06 Group ${world.suffix}`;
        await session.api.internalCreate(["b", "c"], { title: groupTitle });
        const contact = world.contact("c7");
        const text = `pch06 checkpoint ${world.suffix}`;
        await world.inbound("w3", contact, { text });
        const conversation = await waitForConversation(world, contact, "w3");
        await session.gotoInternal();
        await waitForLiveList(session);
        await expect(session.ui.internalRowName(actors.b.name)).toHaveText(actors.b.name, {
            timeout: 15_000,
        });
        await expect(session.ui.internalRow(groupTitle)).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.rowByConversationId(conversation.id)).toBeVisible({
            timeout: 15_000,
        });
        const notNow = session.page.getByRole("button", { name: t("notifications.promptDismiss") });
        if ((await notNow.count()) > 0) {
            await notNow.first().click();
        }
        await captureScreenshot(session, testInfo, "mixed-list");
        await session.ui.rowByConversationId(conversation.id).locator("a").click();
        await expect(
            session.ui
                .conversationRegion()
                .getByRole("heading", { level: 1, name: contact.name }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(session.ui.messageItem(text)).toBeVisible({ timeout: 15_000 });
        const backModal = session.page.getByRole("button", { name: t("notifications.promptDismiss") });
        if ((await backModal.count()) > 0) {
            await backModal.first().click();
        }
        await captureScreenshot(session, testInfo, "personal-conversation");
    },
);
