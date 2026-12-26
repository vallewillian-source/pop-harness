import { expect, test, userForRole, type E2eOrg } from "../fixtures";
import {
    ContactsScreenPage,
    contactAvatarPath,
    contactPath,
    contactsListPath,
    fictionalDigits,
    fictionalJid,
    fetchContacts,
    requestStatus,
    requestSync,
    seedCompanyChannel,
    setSinkContacts,
    snapshotContact,
    upsertSinkContacts,
    waitForChannelContact,
    waitForOrgContact,
} from "../fixtures/contacts";
import { t } from "../fixtures/i18n";
import {
    connectLine,
    createOwnersOrg,
    listConversations,
    listMessages,
    mintActorToken,
    type OwnersStack,
} from "../fixtures/owners";

const OPERATOR_ACTOR = "user:usr_e2e_operator";
const OWNER_SUB = "usr_ctt17_owner";
const PEER_SUB = "usr_ctt17_peer";
const MANAGER_SUB = "usr_ctt17_manager";

test("[CTT17-JOURNEY] sync, inbound message, org contact, details and new conversation", async ({
    api,
    harness,
    sink,
    org,
    loginAs,
}) => {
    const channel = await seedCompanyChannel(api, harness, sink, org, [OPERATOR_ACTOR]);
    const aliceDigits = fictionalDigits(101);
    const brunoDigits = fictionalDigits(102);
    const carlaDigits = fictionalDigits(103);

    await setSinkContacts(sink, channel.instance, [
        snapshotContact(aliceDigits, "Alice Profile"),
        snapshotContact(brunoDigits, "Bruno Profile"),
    ]);
    await requestSync(api, org.token, org.id, channel.integrationId);
    const alice = await waitForChannelContact(api, org, channel.integrationId, aliceDigits);
    expect(alice.name).toContain("Alice");

    await upsertSinkContacts(sink, channel.instance, [
        { id: fictionalJid(aliceDigits), name: "Alice Saved" },
    ]);
    await expect
        .poll(
            async () => {
                const detail = await api.request<{ name: string }>(
                    "GET",
                    contactPath(org.id, alice.id),
                    org.token,
                );
                return detail.name;
            },
            { timeout: 60_000 },
        )
        .toBe("Alice Saved");

    await sink.inbound.text(channel.instance, {
        jid: fictionalJid(carlaDigits),
        pushName: "Carla Profile",
        text: "Hello from the contacts fixture",
    });
    const carla = await waitForOrgContact(api, org, carlaDigits);
    expect(carla.name).toContain("Carla");

    const context = await loginAs("operator");
    const page = await context.newPage();
    const screen = new ContactsScreenPage(page, harness.baseUrl);

    await screen.goto(org.id, { integration_id: channel.integrationId });
    await screen.expectRow("Alice Saved");
    await screen.expectRow("Bruno Profile");

    await screen.goto(org.id);
    await screen.openRow("Carla Profile");
    await screen.expectDetails("Carla Profile");

    const marker = `CTT17 first message ${Date.now()}`;
    await screen.goto(org.id, { integration_id: channel.integrationId });
    await screen.openRow("Bruno Profile");
    await screen.expectDetails("Bruno Profile");
    await screen.openNewConversation();
    await screen.messageField().fill(marker);
    await screen.sendButton().click();

    await expect
        .poll(
            async () => {
                const outbound = await sink.outbound(channel.instance);
                return outbound.some(
                    (record) => record.kind === "sendText" && (record.text ?? "").includes(marker),
                );
            },
            { timeout: 60_000 },
        )
        .toBe(true);

    const stack: OwnersStack = { baseUrl: harness.baseUrl, globalToken: harness.globalToken, api };
    await expect
        .poll(
            async () => {
                const conversations = await listConversations(stack, org);
                const conversation = conversations.find(
                    (item) => (item.external_peer ?? "").replace(/\D/g, "") === brunoDigits,
                );
                if (conversation === undefined) {
                    return false;
                }
                const messages = await listMessages(stack, org, conversation.id);
                return messages.some((message) => (message.text ?? "").includes(marker));
            },
            { timeout: 60_000 },
        )
        .toBe(true);

    const conversation = (await listConversations(stack, org)).find(
        (item) => (item.external_peer ?? "").replace(/\D/g, "") === brunoDigits,
    );
    expect(conversation).toBeDefined();
    if (conversation === undefined) {
        throw new Error("conversation for the channel contact was not created");
    }

    await sink.inbound.text(channel.instance, {
        jid: fictionalJid(brunoDigits),
        pushName: "Bruno Profile",
        text: "CTT17 reply marker",
    });
    await expect
        .poll(
            async () => {
                const messages = await listMessages(stack, org, conversation.id);
                return messages.some((message) =>
                    (message.text ?? "").includes("CTT17 reply marker"),
                );
            },
            { timeout: 60_000 },
        )
        .toBe(true);
});

test("[CTT17-PRIVACY] personal line contacts are visible only to the owner", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const stack: OwnersStack = { baseUrl: harness.baseUrl, globalToken: harness.globalToken, api };
    const { org } = await createOwnersOrg(stack, "ctt17");
    const ownersOrg: E2eOrg = org;
    const ownerActorId = `user:${OWNER_SUB}`;

    const line = await connectLine(stack, ownersOrg, sink, {
        label: "ctt17-personal",
        ownerActorId,
    });

    const peteDigits = fictionalDigits(201);
    await setSinkContacts(sink, line.instance, [
        snapshotContact(peteDigits, "Pete Example"),
    ]);

    const ownerUser = userForRole("operator", org.tenant, {
        sub: OWNER_SUB,
        name: "CTT17 Owner",
        email: "ctt17-owner@e2e.invalid",
    });
    const peerUser = userForRole("operator", org.tenant, {
        sub: PEER_SUB,
        name: "CTT17 Peer",
        email: "ctt17-peer@e2e.invalid",
    });
    const managerUser = userForRole("manager", org.tenant, {
        sub: MANAGER_SUB,
        name: "CTT17 Manager",
        email: "ctt17-manager@e2e.invalid",
    });

    const ownerToken = await mintActorToken(identity, org, ownerUser);
    const peerToken = await mintActorToken(identity, org, peerUser);
    const managerToken = await mintActorToken(identity, org, managerUser);
    await requestSync(api, ownerToken, org.id, line.integration.id);

    let peteId = "";
    await expect
        .poll(
            async () => {
                const body = await fetchContacts(api, ownerToken, org.id, {
                    integrationId: line.integration.id,
                    limit: 200,
                });
                const found = body.items.find(
                    (item) => (item.phone ?? "").replace(/\D/g, "") === peteDigits,
                );
                peteId = found?.id ?? "";
                return peteId;
            },
            { timeout: 90_000 },
        )
        .not.toBe("");

    expect(await requestStatus(api, "GET", contactPath(org.id, peteId), ownerToken)).toBe(200);
    expect(await requestStatus(api, "GET", contactPath(org.id, peteId), peerToken)).toBe(404);
    expect(await requestStatus(api, "GET", contactPath(org.id, peteId), managerToken)).toBe(404);
    expect(
        await requestStatus(api, "GET", contactAvatarPath(org.id, peteId), peerToken),
    ).toBe(404);
    expect(
        await requestStatus(api, "GET", contactAvatarPath(org.id, peteId), managerToken),
    ).toBe(404);
    const ownerAvatarStatus = await requestStatus(
        api,
        "GET",
        contactAvatarPath(org.id, peteId),
        ownerToken,
    );
    expect(ownerAvatarStatus).not.toBe(403);

    for (const [label, token] of [
        ["peer", peerToken],
        ["manager", managerToken],
    ] as const) {
        const channelStatus = await requestStatus(
            api,
            "GET",
            contactsListPath(org.id, {
                integrationId: line.integration.id,
                limit: 200,
            }),
            token,
        );
        expect(channelStatus, label).toBe(404);
        const search = await fetchContacts(api, token, org.id, { q: "Pete", limit: 200 });
        expect(search.items.some((item) => item.id === peteId), label).toBe(false);
        const orgList = await fetchContacts(api, token, org.id, { limit: 200 });
        expect(orgList.items.some((item) => item.id === peteId), label).toBe(false);
    }

    const ownerContext = await loginAs(
        "operator",
        { sub: OWNER_SUB, name: "CTT17 Owner", email: "ctt17-owner@e2e.invalid" },
        { org: ownersOrg },
    );
    const ownerPage = await ownerContext.newPage();
    const ownerScreen = new ContactsScreenPage(ownerPage, harness.baseUrl);
    await ownerScreen.gotoContact(org.id, line.integration.id, peteId);
    await expect(ownerPage.getByText("Pete Example").first()).toBeVisible({ timeout: 30_000 });

    const managerContext = await loginAs(
        "manager",
        { sub: MANAGER_SUB, name: "CTT17 Manager", email: "ctt17-manager@e2e.invalid" },
        { org: ownersOrg },
    );
    const managerPage = await managerContext.newPage();
    const managerScreen = new ContactsScreenPage(managerPage, harness.baseUrl);
    await managerScreen.gotoContact(org.id, line.integration.id, peteId);
    await expect
        .poll(
            async () => {
                const notFound = await managerPage
                    .getByText(t("contacts.notFoundTitle"))
                    .count();
                const searchVisible = await managerScreen.searchBox().isVisible();
                const pete = await managerPage.getByText("Pete Example").count();
                return pete === 0 && (notFound > 0 || searchVisible);
            },
            { timeout: 30_000 },
        )
        .toBe(true);
});
