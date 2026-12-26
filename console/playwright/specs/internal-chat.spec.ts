import type { Locator, Page } from "@playwright/test";
import {
    expect,
    test,
    userForRole,
    type E2eFixtures,
    type E2eOrg,
    type E2eRole,
    uniquePart,
} from "../fixtures";
import { t } from "../fixtures/i18n";
import { ApiError } from "../harness/api";
import { createDepartment, setDepartmentMembers } from "../harness/seed";
import { InternalChatPage } from "../pages/internal-chat";

interface Person {
    role: E2eRole;
    sub: string;
    name: string;
    email: string;
    actorId: string;
}

function person(role: E2eRole, label: string, suffix: string): Person {
    const sub = `usr_int_${label}_${suffix}`;
    return {
        role,
        sub,
        name: `E2E Int ${label} ${suffix}`,
        email: `${sub}@e2e.invalid`,
        actorId: `user:${sub}`,
    };
}

async function seedDepartment(org: E2eOrg, name: string, people: Person[]): Promise<void> {
    const department = await createDepartment(org.api, org.token, org.id, { name });
    await setDepartmentMembers(
        org.api,
        org.token,
        org.id,
        department.id,
        people.map((item) => item.actorId),
    );
}

interface WarmedPerson {
    person: Person;
    page: InternalChatPage;
}

async function warmPerson(
    loginAs: E2eFixtures["loginAs"],
    harness: { baseUrl: string },
    org: E2eOrg,
    person: Person,
): Promise<WarmedPerson> {
    const context = await loginAs(person.role, {
        sub: person.sub,
        name: person.name,
        email: person.email,
    });
    const page = new InternalChatPage(await context.newPage(), harness.baseUrl);
    await page.gotoList(org.id);
    return { person, page };
}

async function tokenFor(
    identity: E2eFixtures["identity"],
    org: E2eOrg,
    person: Person,
): Promise<string> {
    const user = userForRole(person.role, org.tenant, {
        sub: person.sub,
        name: person.name,
        email: person.email,
    });
    return identity.mint(user, { org_id: org.tenant, roles: [person.role] });
}

interface InternalConversationListItem {
    id: string;
    participants: { actor_id: string }[];
    unread?: number;
}

async function listConversationsAs(org: E2eOrg, token: string): Promise<InternalConversationListItem[]> {
    const page = await org.api.request<{ items: InternalConversationListItem[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/internal-conversations?limit=200`,
        token,
    );
    return page.items;
}

async function unreadFor(org: E2eOrg, token: string, conversationId: string): Promise<number> {
    const items = await listConversationsAs(org, token);
    return items.find((item) => item.id === conversationId)?.unread ?? -1;
}

function conversationIdFromUrl(url: string): string {
    const parts = url.split("/internal/");
    return parts.length > 1 ? (parts[1] ?? "").split("/")[0] ?? "" : "";
}

async function expectConversationUrl(page: InternalChatPage): Promise<string> {
    await expect
        .poll(() => conversationIdFromUrl(page.page.url()), { timeout: 30_000 })
        .not.toBe("");
    return conversationIdFromUrl(page.page.url());
}

const PNG_1X1 = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    "base64",
);

test("[INT-01] direct conversation created in the ui reaches the colleague @smoke", async ({
    harness,
    org,
    loginAs,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("operator", "bob", suffix);
    await seedDepartment(org, `Int01 Dept ${suffix}`, [alice, bob]);
    const bobSide = await warmPerson(loginAs, harness, org, bob);
    const aliceSide = await warmPerson(loginAs, harness, org, alice);

    await aliceSide.page.openNewConversation();
    await expect(aliceSide.page.colleagueRadio(bob.name)).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.colleagueRadio(bob.name).click();
    await aliceSide.page.startConversationButton().click();
    await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(bob.name)).toBeVisible({ timeout: 30_000 });
    await expect(aliceSide.page.page.getByText(t("internal.directTag"))).toBeVisible({
        timeout: 15_000,
    });

    const message = `int01 hello ${suffix}`;
    await aliceSide.page.sendMessage(message);
    await aliceSide.page.expectMessageVisible(message);

    await expect(bobSide.page.page.getByText(message)).toBeVisible({ timeout: 30_000 });
    await bobSide.page.openConversation(alice.name);
    await bobSide.page.expectMessageVisible(message);
});

test("[INT-02] live unread badge divider attachment and read receipt across two contexts @smoke", async ({
    harness,
    org,
    loginAs,
    identity,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("operator", "bob", suffix);
    await seedDepartment(org, `Int02 Dept ${suffix}`, [alice, bob]);
    const bobSide = await warmPerson(loginAs, harness, org, bob);
    const aliceSide = await warmPerson(loginAs, harness, org, alice);

    await aliceSide.page.openNewConversation();
    await aliceSide.page.colleagueRadio(bob.name).click();
    await aliceSide.page.startConversationButton().click();
    const conversationId = await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(bob.name)).toBeVisible({ timeout: 30_000 });

    const first = `int02 first ${suffix}`;
    const second = `int02 second ${suffix}`;
    await expect(bobSide.page.conversationLink(alice.name)).toBeVisible({ timeout: 30_000 });
    await aliceSide.page.sendMessage(first);
    await aliceSide.page.expectMessageVisible(first);
    await bobSide.page.expectUnread(alice.name, 1);
    await expect(bobSide.page.page.getByText(first)).toBeVisible({ timeout: 30_000 });
    await aliceSide.page.sendMessage(second);
    await aliceSide.page.expectMessageVisible(second);
    await bobSide.page.expectUnread(alice.name, 2);

    await bobSide.page.openConversation(alice.name);
    await bobSide.page.expectDividerVisible(2);
    await bobSide.page.expectMessageVisible(first);
    await bobSide.page.expectMessageVisible(second);

    const fileName = `e2e-int02-${suffix}.png`;
    await aliceSide.page.attachPng(fileName, PNG_1X1);
    await aliceSide.page.expectAttachmentVisible(fileName);
    const bobTokenEarly = await tokenFor(identity, org, bob);
    await expect
        .poll(
            async () => {
                const page = await org.api.request<{
                    items: { attachments?: { name?: string }[] | null }[];
                }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/internal-conversations/${conversationId}/messages?limit=200`,
                    bobTokenEarly,
                );
                return page.items.some((item) =>
                    (item.attachments ?? []).some((attachment) => attachment.name === fileName),
                );
            },
            { timeout: 15_000 },
        )
        .toBe(true);
    await bobSide.page.gotoConversation(org.id, conversationId);
    await bobSide.page.expectAttachmentVisible(fileName);

    const bobToken = await tokenFor(identity, org, bob);
    await expect
        .poll(() => unreadFor(org, bobToken, conversationId), { timeout: 15_000 })
        .toBe(0);
    await bobSide.page.expectNoUnread(alice.name);
});

test("[INT-03] three-person group creator adds and manager removes with system events", async ({
    harness,
    org,
    loginAs,
    identity,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("manager", "bob", suffix);
    const carol = person("operator", "carol", suffix);
    const dave = person("operator", "dave", suffix);
    await seedDepartment(org, `Int03 Dept ${suffix}`, [alice, bob, carol, dave]);
    await warmPerson(loginAs, harness, org, dave);
    await warmPerson(loginAs, harness, org, carol);
    const bobSide = await warmPerson(loginAs, harness, org, bob);
    const aliceSide = await warmPerson(loginAs, harness, org, alice);

    const groupName = `Int03 Group ${suffix}`;
    await aliceSide.page.openNewConversation();
    await aliceSide.page.groupTypeButton().click();
    await aliceSide.page.groupNameInput().fill(groupName);
    await expect(aliceSide.page.colleagueCheckbox(dave.name)).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.colleagueCheckbox(bob.name).click();
    await aliceSide.page.colleagueCheckbox(carol.name).click();
    await aliceSide.page.startConversationButton().click();
    const conversationId = await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(groupName)).toBeVisible({ timeout: 30_000 });
    await expect(aliceSide.page.participantsCountText(groupName, 3)).toBeVisible({
        timeout: 15_000,
    });

    await aliceSide.page.openParticipantsDrawer();
    await aliceSide.page.addColleague(dave.name);
    await expect(aliceSide.page.participantRow(dave.name)).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.closeParticipantsDrawer();
    await aliceSide.page.expectSystemVisible(
        t("internal.systemAddedParticipant", { actor: alice.name, member: dave.name }),
    );

    await bobSide.page.openConversation(groupName);
    await bobSide.page.openParticipantsDrawer();
    await bobSide.page.removeColleague(dave.name);
    await bobSide.page.closeParticipantsDrawer();
    await bobSide.page.expectSystemVisible(
        t("internal.systemRemovedParticipant", { actor: bob.name, member: dave.name }),
    );
    await aliceSide.page.expectSystemVisible(
        t("internal.systemRemovedParticipant", { actor: bob.name, member: dave.name }),
    );

    const aliceToken = await tokenFor(identity, org, alice);
    const items = await listConversationsAs(org, aliceToken);
    const group = items.find((item) => item.id === conversationId);
    expect(group).toBeDefined();
    expect(new Set((group?.participants ?? []).map((item) => item.actor_id))).toEqual(
        new Set([alice.actorId, bob.actorId, carol.actorId]),
    );
});

test("[INT-04] leaving a group denies direct access afterwards", async ({
    harness,
    org,
    loginAs,
    identity,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("operator", "bob", suffix);
    const carol = person("operator", "carol", suffix);
    await seedDepartment(org, `Int04 Dept ${suffix}`, [alice, bob, carol]);
    await warmPerson(loginAs, harness, org, bob);
    const carolSide = await warmPerson(loginAs, harness, org, carol);
    const aliceSide = await warmPerson(loginAs, harness, org, alice);

    const groupName = `Int04 Group ${suffix}`;
    await aliceSide.page.openNewConversation();
    await aliceSide.page.groupTypeButton().click();
    await aliceSide.page.groupNameInput().fill(groupName);
    await aliceSide.page.colleagueCheckbox(bob.name).click();
    await aliceSide.page.colleagueCheckbox(carol.name).click();
    await aliceSide.page.startConversationButton().click();
    const conversationId = await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(groupName)).toBeVisible({ timeout: 30_000 });

    await carolSide.page.openConversation(groupName);
    await carolSide.page.openParticipantsDrawer();
    await carolSide.page.leaveGroup(groupName);
    await expect
        .poll(() => carolSide.page.page.url(), { timeout: 15_000 })
        .toContain("/inbox/internal");
    await expect
        .poll(() => carolSide.page.conversationLink(groupName).count(), { timeout: 15_000 })
        .toBe(0);

    await aliceSide.page.expectSystemVisible(
        t("internal.systemLeftGroup", { member: carol.name }),
    );

    await carolSide.page.gotoConversation(org.id, conversationId);
    await carolSide.page.expectUnavailable();

    const carolToken = await tokenFor(identity, org, carol);
    let status = 0;
    try {
        await org.api.request(
            "GET",
            `/admin/v1/orgs/${org.id}/internal-conversations/${conversationId}/messages?limit=200`,
            carolToken,
        );
    } catch (error) {
        status = error instanceof ApiError ? error.status : -1;
    }
    expect(status).toBe(404);
});

function internalHistory(page: Page): Locator {
    return page.getByRole("list", { name: t("internal.composerLabel") });
}

function internalRow(page: Page, text: string): Locator {
    return internalHistory(page)
        .locator("li.poph-conv-msg")
        .filter({ has: page.getByText(text, { exact: true }) });
}

function internalQuote(row: Locator): Locator {
    return row.locator(".poph-reply-quote");
}

function internalBanner(page: Page): Locator {
    return page.locator(".poph-reply-banner");
}

async function dismissInternalPrompt(page: Page): Promise<void> {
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

async function openInternalReply(page: Page, row: Locator): Promise<void> {
    await row.scrollIntoViewIfNeeded();
    await row.hover().catch(() => undefined);
    await row.getByRole("button", { name: t("conversation.reply.more") }).click();
    await expect(page.getByRole("menu", { name: t("conversation.reply.more") })).toBeVisible({
        timeout: 15_000,
    });
    await page.getByRole("menuitem", { name: t("conversation.reply.action") }).click();
    await expect(internalBanner(page)).toBeVisible({ timeout: 15_000 });
}

async function listAllInternalMessages(
    org: E2eOrg,
    token: string,
    conversationId: string,
): Promise<{ items: Array<{ id: string; text: string; reply?: unknown }> }> {
    const collected: Array<{ id: string; text: string; reply?: unknown }> = [];
    let cursor: string | null = null;
    for (let pageIndex = 0; pageIndex < 20; pageIndex += 1) {
        let query = "?limit=200";
        if (cursor !== null) {
            query += `&cursor=${encodeURIComponent(cursor)}`;
        }
        const batch: {
            items: Array<{ id: string; text: string; reply?: unknown }>;
            next_cursor: string | null;
        } = await org.api.request(
            "GET",
            `/admin/v1/orgs/${org.id}/internal-conversations/${conversationId}/messages${query}`,
            token,
        );
        collected.push(...batch.items);
        if (batch.next_cursor === null || batch.next_cursor === "") {
            break;
        }
        cursor = batch.next_cursor;
    }
    return { items: collected };
}

test("[INT-05] internal direct and group replies quote text and files", async ({
    harness,
    org,
    loginAs,
    identity,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("operator", "bob", suffix);
    const carol = person("operator", "carol", suffix);
    await seedDepartment(org, `Int05 Dept ${suffix}`, [alice, bob, carol]);
    await warmPerson(loginAs, harness, org, carol);
    const bobSide = await warmPerson(loginAs, harness, org, bob);
    const aliceSide = await warmPerson(loginAs, harness, org, alice);
    const alicePage = aliceSide.page.page;
    const bobPage = bobSide.page.page;
    await dismissInternalPrompt(alicePage);
    await dismissInternalPrompt(bobPage);

    await aliceSide.page.openNewConversation();
    await expect(aliceSide.page.colleagueRadio(bob.name)).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.colleagueRadio(bob.name).click();
    await aliceSide.page.startConversationButton().click();
    const directId = await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(bob.name)).toBeVisible({ timeout: 30_000 });
    await bobSide.page.openConversation(alice.name);

    await bobSide.page.sendMessage("int05 direct original");
    await aliceSide.page.expectMessageVisible("int05 direct original");
    const directOriginal = internalRow(alicePage, "int05 direct original").first();
    await openInternalReply(alicePage, directOriginal);
    await expect(internalBanner(alicePage)).toHaveAttribute(
        "aria-label",
        t("conversation.reply.replyingTo", { name: bob.name }),
    );
    await expect(internalQuote(internalBanner(alicePage))).toContainText(bob.name);
    await expect(aliceSide.page.composer()).toBeFocused();
    await aliceSide.page.composer().fill("int05 direct reply");
    await aliceSide.page.sendButton().click();
    await aliceSide.page.expectMessageVisible("int05 direct reply");
    const directReply = internalRow(alicePage, "int05 direct reply");
    await expect(internalQuote(directReply)).toContainText(bob.name);
    await expect(internalQuote(directReply)).toContainText("int05 direct original");
    await expect(
        bobSide.page.timeline().getByText("int05 direct reply", { exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    await internalQuote(directReply).click();
    await expect(directOriginal).toHaveClass(/poph-conv-msg--jump/, { timeout: 15_000 });

    await openInternalReply(alicePage, directOriginal);
    await aliceSide.page.composer().fill("int05 direct file");
    await alicePage.locator('input[type="file"]').setInputFiles({
        name: `int05-direct-${suffix}.png`,
        mimeType: "image/png",
        buffer: PNG_1X1,
    });
    await expect(
        alicePage
            .getByRole("group", { name: t("conversation.files.queueLabel") })
            .getByText(`int05-direct-${suffix}.png`),
    ).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.sendButton().click();
    await aliceSide.page.expectAttachmentVisible(`int05-direct-${suffix}.png`);
    const directFileRow = internalRow(alicePage, `int05-direct-${suffix}.png`);
    await expect(internalQuote(directFileRow)).toContainText(bob.name);
    await expect(internalQuote(directFileRow)).toContainText("int05 direct original");

    const groupName = `Int05 Group ${suffix}`;
    await aliceSide.page.openNewConversation();
    await aliceSide.page.groupTypeButton().click();
    await aliceSide.page.groupNameInput().fill(groupName);
    await expect(aliceSide.page.colleagueCheckbox(bob.name)).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.colleagueCheckbox(bob.name).click();
    await aliceSide.page.colleagueCheckbox(carol.name).click();
    await aliceSide.page.startConversationButton().click();
    await expectConversationUrl(aliceSide.page);
    await expect(aliceSide.page.threadHeading(groupName)).toBeVisible({ timeout: 30_000 });
    await bobSide.page.openConversation(groupName);
    await bobSide.page.sendMessage("int05 group original");
    await aliceSide.page.expectMessageVisible("int05 group original");
    const groupOriginal = internalRow(alicePage, "int05 group original").first();
    await openInternalReply(alicePage, groupOriginal);
    await expect(internalQuote(internalBanner(alicePage))).toContainText(bob.name);
    await aliceSide.page.composer().fill("int05 group reply");
    await aliceSide.page.sendButton().click();
    await aliceSide.page.expectMessageVisible("int05 group reply");
    const groupReply = internalRow(alicePage, "int05 group reply");
    await expect(internalQuote(groupReply)).toContainText(bob.name);
    await expect(internalQuote(groupReply)).toContainText("int05 group original");
    await internalQuote(groupReply).click();
    await expect(groupOriginal).toHaveClass(/poph-conv-msg--jump/, { timeout: 15_000 });

    await openInternalReply(alicePage, groupOriginal);
    await aliceSide.page.composer().fill("int05 group file");
    await alicePage.locator('input[type="file"]').setInputFiles({
        name: `int05-group-${suffix}.png`,
        mimeType: "image/png",
        buffer: PNG_1X1,
    });
    await expect(
        alicePage
            .getByRole("group", { name: t("conversation.files.queueLabel") })
            .getByText(`int05-group-${suffix}.png`),
    ).toBeVisible({ timeout: 15_000 });
    await aliceSide.page.sendButton().click();
    await aliceSide.page.expectAttachmentVisible(`int05-group-${suffix}.png`);
    const groupFileRow = internalRow(alicePage, `int05-group-${suffix}.png`);
    await expect(internalQuote(groupFileRow)).toContainText(bob.name);
    await expect(internalQuote(groupFileRow)).toContainText("int05 group original");

    const aliceToken = await tokenFor(identity, org, alice);
    const stored = await listAllInternalMessages(org, aliceToken, directId);
    const storedReply = stored.items.find((item) => item.text === "int05 direct reply");
    expect(storedReply).toBeDefined();
    expect(JSON.stringify(storedReply?.reply)).toContain("int05 direct original");
});

test("[INT-06] internal conversation loads all 201 messages and quotes the newest one", async ({
    harness,
    org,
    loginAs,
    identity,
}) => {
    const suffix = uniquePart();
    const alice = person("operator", "alice", suffix);
    const bob = person("operator", "bob", suffix);
    await seedDepartment(org, `Int06 Dept ${suffix}`, [alice, bob]);
    const aliceToken = await tokenFor(identity, org, alice);
    const bobToken = await tokenFor(identity, org, bob);
    const created = await org.api.request<{ id: string }>(
        "POST",
        `/admin/v1/orgs/${org.id}/internal-conversations`,
        aliceToken,
        { participant_ids: [bob.actorId] },
    );
    for (let index = 1; index <= 201; index += 1) {
        await org.api.request(
            "POST",
            `/admin/v1/orgs/${org.id}/internal-conversations/${created.id}/messages`,
            bobToken,
            { text: `int06 message ${String(index).padStart(3, "0")}` },
        );
    }
    const stored = await listAllInternalMessages(org, aliceToken, created.id);
    const lastStored = stored.items.find((item) => item.text === "int06 message 201");
    expect(lastStored).toBeDefined();
    const aliceSide = await warmPerson(loginAs, harness, org, alice);
    await aliceSide.page.gotoConversation(org.id, created.id);
    await dismissInternalPrompt(aliceSide.page.page);
    await aliceSide.page.expectMessageVisible("int06 message 201", 60_000);
    await expect(aliceSide.page.timeline().locator("li.poph-conv-msg")).toHaveCount(201, {
        timeout: 30_000,
    });
    const lastRow = internalRow(aliceSide.page.page, "int06 message 201").first();
    await openInternalReply(aliceSide.page.page, lastRow);
    await expect(internalQuote(internalBanner(aliceSide.page.page))).toContainText(
        "int06 message 201",
    );
    await aliceSide.page.composer().fill("int06 reply to 201");
    await aliceSide.page.sendButton().click();
    await aliceSide.page.expectMessageVisible("int06 reply to 201");
    const replyRow = internalRow(aliceSide.page.page, "int06 reply to 201");
    await expect(internalQuote(replyRow)).toContainText("int06 message 201");
    const all = await listAllInternalMessages(org, aliceToken, created.id);
    const replyStored = all.items.find((item) => item.text === "int06 reply to 201");
    expect(JSON.stringify(replyStored?.reply)).toContain(lastStored?.id ?? "");
});
