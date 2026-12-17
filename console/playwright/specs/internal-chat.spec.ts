import { randomUUID } from "node:crypto";
import {
    expect,
    test,
    userForRole,
    type E2eFixtures,
    type E2eOrg,
    type E2eRole,
} from "../fixtures";
import { t } from "../fixtures/i18n";
import { ApiError } from "../harness/api";
import { createDepartment, setDepartmentMembers } from "../harness/seed";
import { InternalChatPage } from "../pages/internal-chat";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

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
