import { expect, test, userForRole, type E2eFixtures, type E2eOrg } from "../fixtures";
import {
    CUX_NOW,
    CUX_PRIVATE_LABEL_GUARD,
    CUX_SOURCE_IDS,
    ContactsScreenPage,
    buildCuxContacts,
    buildCuxSources,
    buildCuxUnnamedContacts,
    contactAvatarPath,
    contactPath,
    contactsListPath,
    fictionalDigits,
    fictionalJid,
    fetchContacts,
    installSyntheticContactsRoutes,
    requestStatus,
    requestSync,
    saveEvidenceScreenshot,
    seedCompanyChannel,
    setSinkContacts,
    snapshotContact,
    upsertSinkContacts,
    waitForChannelContact,
    waitForOrgContact,
    type SyntheticContactsScenario,
} from "../fixtures/contacts";
import { t, tPt } from "../fixtures/i18n";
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
    await screen.openNewConversation();
    const dialog = page.getByRole("dialog", { name: t("activeContact.title") });
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await dialog
        .getByRole("combobox", { name: t("activeContact.fieldTarget") })
        .click();
    const brunoOption = dialog.getByRole("option", { name: /Bruno Profile/ }).first();
    await expect(brunoOption).toBeVisible({ timeout: 30_000 });
    await brunoOption.click();
    await expect(dialog.getByRole("button", { name: t("activeContact.change") })).toBeVisible({
        timeout: 30_000,
    });
    await dialog
        .getByRole("radio", { name: new RegExp(t("activeContact.destinationDepartment")) })
        .click();
    const openButton = dialog.getByRole("button", { name: t("activeContact.open") });
    await expect(openButton).toBeEnabled({ timeout: 30_000 });
    await openButton.click();
    const composer = page.getByRole("textbox", { name: t("conversation.composerLabel") });
    await expect(composer).toBeVisible({ timeout: 30_000 });
    await expect(composer).toBeFocused({ timeout: 30_000 });
    await composer.fill(marker);
    await page.locator(".poph-conv-composer__send").click();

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

async function openSyntheticContactsPage(
    loginAs: E2eFixtures["loginAs"],
    prefs: E2eFixtures["prefs"],
    baseUrl: string,
    orgId: string,
    options: {
        theme?: "dark" | "light";
        locale?: "en-US" | "pt-BR";
        viewport?: { width: number; height: number };
        scenario?: SyntheticContactsScenario;
        params?: Record<string, string>;
    } = {},
) {
    const context = await loginAs("operator");
    await prefs(context, {
        theme: options.theme ?? "dark",
        locale: options.locale ?? "en-US",
        mode: "essential",
        rail: "expanded",
    });
    const page = await context.newPage();
    if (options.viewport) {
        await page.setViewportSize(options.viewport);
    }
    const routeState = await installSyntheticContactsRoutes(
        page,
        orgId,
        options.scenario ?? {},
    );
    const screen = new ContactsScreenPage(page, baseUrl);
    await screen.goto(orgId, options.params ?? {});
    return { page, screen, routeState };
}

test("[CUX-01-LIST] grouped table renders # before A-Z with click and keyboard LetterIndex", async ({
    harness,
    org,
    loginAs,
    prefs,
}) => {
    const { page, screen } = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id);
    await screen.expectRow("123 Reception");
    await screen.expectRow("\u00c1lvaro Costa");

    const sectionLetters = await page
        .locator(".poph-contacts__table tbody[data-letter]")
        .evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-letter")));
    expect(sectionLetters).toEqual(["#", "A", "B", "Z"]);

    const slider = page.getByTestId("contacts-letter-index");
    await expect(slider).toBeVisible();
    const railLetters = await slider
        .locator("[data-letter]")
        .evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-letter")));
    expect(railLetters).toEqual("#ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""));
    expect(slider.locator("[data-letter='#']")).toHaveAttribute("data-present", "true");
    expect(slider.locator("[data-letter='C']")).toHaveAttribute("data-present", "false");

    await slider.locator("[data-letter='Z']").click();
    await expect(page.getByTestId("contacts-letter-announcement")).toContainText("Z, 1 contact");
    await expect(slider.locator("[data-letter='Z']")).toHaveAttribute("data-current", "true");

    await slider.focus();
    await page.keyboard.press("Home");
    await expect(page.getByTestId("contacts-letter-announcement")).toContainText(
        `${t("contacts.otherCharacters")}, 2 contacts`,
    );
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("contacts-letter-announcement")).toContainText("A, 2 contacts");
    await page.keyboard.press("End");
    await expect(page.getByTestId("contacts-letter-announcement")).toContainText("Z, 1 contact");
    await page.keyboard.press("ArrowUp");
    await expect(page.getByTestId("contacts-letter-announcement")).toContainText("B, 1 contact");
});

test("[CUX-02-SOURCE-PICKER] grouped source picker shows rich metadata, straight bar and personal privacy", async ({
    harness,
    org,
    loginAs,
    prefs,
}, testInfo) => {
    const { page, screen } = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id);
    await screen.expectRow("Alice Novak");

    const sourceButton = page.locator(".poph-contacts__source");
    await sourceButton.click();

    const dialog = page.getByRole("dialog", { name: t("contacts.chooseSource") });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("heading", { name: t("contacts.organizationGroup") })).toBeVisible();
    await expect(dialog.getByRole("heading", { name: t("contacts.channelsGroup") })).toBeVisible();

    const activeButton = dialog.locator("button[aria-pressed='true']");
    await expect(activeButton).toContainText(t("contacts.orgOption"));
    const indicatorMetrics = await activeButton.evaluate((node) => {
        const before = getComputedStyle(node, "::before");
        return {
            content: before.content,
            width: before.width,
            borderRadius: before.borderRadius,
            left: before.left,
            position: before.position,
        };
    });
    expect(indicatorMetrics.content).not.toBe("none");
    expect(indicatorMetrics.position).toBe("absolute");
    expect(indicatorMetrics.left).toBe("0px");
    expect(indicatorMetrics.width).toBe("3px");

    await expect(dialog).toContainText("+55 (11) 91234-5678");
    await expect(dialog).toContainText(t("contacts.assistantNamed", { name: "Support Bot" }));
    await expect(dialog).toContainText(t("contacts.connected"));
    await expect(dialog).toContainText(t("contacts.userNamed", { name: "Alex" }));
    await expect(dialog).toContainText(t("contacts.personalOption"));
    await expect(dialog).toContainText(t("contacts.ownerUnknown"));
    await expect(dialog).toContainText(t("contacts.connecting"));
    await expect(dialog).toContainText(t("contacts.assistant"));
    await expect(dialog).toContainText(t("contacts.channelDisconnected"));
    await expect(dialog).toContainText(t("contacts.internalUser"));
    await expect(dialog).toContainText(t("contacts.connectionUnknown"));

    expect(await dialog.textContent()).not.toContain(CUX_PRIVATE_LABEL_GUARD);

    await saveEvidenceScreenshot(page, "console-source-picker-dark-en-US.png", async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });

    await dialog.getByRole("button").filter({ hasText: t("contacts.personalOption") }).click();
    await expect(sourceButton).toContainText(t("contacts.personalOption"));
    expect(await sourceButton.textContent()).not.toContain(CUX_PRIVATE_LABEL_GUARD);
});

test("[CUX-03-ORIGINS] origin column shows WhatsApp green, neutral fallback, unknown muted and +N count", async ({
    harness,
    org,
    loginAs,
    prefs,
}) => {
    const { page, screen } = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id);
    await screen.expectRow("Alice Novak");

    const aliceRow = page.locator(".poph-contacts__table tbody tr").filter({ hasText: "Alice Novak" });
    const aliceOrigin = aliceRow.locator(".poph-contacts__origin");
    await expect(aliceOrigin.locator(".poph-contact-origin-label")).toHaveAttribute(
        "data-color",
        "pop/success",
    );
    await expect(aliceOrigin).toContainText("WhatsApp");
    await expect(aliceOrigin).toContainText("Sales Line");
    await expect(aliceOrigin.locator(".poph-contacts__origin-more")).toHaveText("+2");
    const aliceAria = await aliceOrigin.getAttribute("aria-label");
    expect(aliceAria).toContain("WhatsApp");
    expect(aliceAria).toContain("Channel");
    expect(aliceAria).toContain("Old Desk");

    const alvaroRow = page
        .locator(".poph-contacts__table tbody tr")
        .filter({ hasText: "\u00c1lvaro Costa" });
    await expect(alvaroRow.locator(".poph-contact-origin-label")).toHaveAttribute(
        "data-color",
        "pop/text-muted",
    );
    await expect(alvaroRow.locator(".poph-contacts__origin")).toContainText(
        `${t("contacts.integrationUnknown")} \u00b7 Inbox Mail`,
    );

    const symRow = page
        .locator(".poph-contacts__table tbody tr")
        .filter({ hasText: "!Priority Desk" });
    await expect(symRow.locator(".poph-contacts__origin-empty")).toHaveText(t("contacts.noOrigins"));
});

test("[CUX-04-STATES] empty, syncing, disconnected, unnamed, offline, error, sources retry and single clear button", async ({
    harness,
    org,
    loginAs,
    prefs,
}) => {
    const baseSources = [
        ...buildCuxSources(),
        {
            integration_id: CUX_SOURCE_IDS.emptyNever,
            label: "Empty Never",
            kind: "whatsapp",
            primary_identifier: "5511955550001",
            owner_kind: "agent" as const,
            owner_display_name: "Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
        },
        {
            integration_id: CUX_SOURCE_IDS.emptySynced,
            label: "Empty Synced",
            kind: "whatsapp",
            primary_identifier: "5511955550002",
            owner_kind: "agent" as const,
            owner_display_name: "Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
        },
        {
            integration_id: CUX_SOURCE_IDS.syncing,
            label: "Syncing Line",
            kind: "whatsapp",
            primary_identifier: "5511955550003",
            owner_kind: "agent" as const,
            owner_display_name: "Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
        },
        {
            integration_id: CUX_SOURCE_IDS.manyUnnamed,
            label: "Unnamed Line",
            kind: "whatsapp",
            primary_identifier: "5511955550004",
            owner_kind: "agent" as const,
            owner_display_name: "Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
        },
    ];

    const emptyOrg = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id, {
        scenario: {
            sources: baseSources,
            sourcesFailCount: 1,
            orgListMode: "empty",
            channelItems: {
                [CUX_SOURCE_IDS.emptyNever]: [],
                [CUX_SOURCE_IDS.emptySynced]: [],
                [CUX_SOURCE_IDS.syncing]: [],
                [CUX_SOURCE_IDS.disconnectedWa]: [],
                [CUX_SOURCE_IDS.manyUnnamed]: buildCuxUnnamedContacts(),
            },
            channelSync: {
                [CUX_SOURCE_IDS.emptyNever]: {
                    state: "never",
                    last_completed_at: null,
                    total: 0,
                    hidden: 0,
                    error_code: null,
                },
                [CUX_SOURCE_IDS.emptySynced]: {
                    state: "ok",
                    last_completed_at: CUX_NOW,
                    total: 0,
                    hidden: 0,
                    error_code: null,
                },
                [CUX_SOURCE_IDS.syncing]: {
                    state: "syncing",
                    last_completed_at: null,
                    total: 0,
                    hidden: 0,
                    error_code: null,
                },
                [CUX_SOURCE_IDS.disconnectedWa]: {
                    state: "ok",
                    last_completed_at: CUX_NOW,
                    total: 0,
                    hidden: 0,
                    error_code: null,
                },
                [CUX_SOURCE_IDS.manyUnnamed]: {
                    state: "ok",
                    last_completed_at: CUX_NOW,
                    total: 4,
                    hidden: 0,
                    error_code: null,
                },
            },
        },
    });
    const page = emptyOrg.page;
    await expect(page.getByText(t("contacts.emptyOrgTitle"))).toBeVisible();
    await expect(page.getByText(t("contacts.sourcesError"))).toBeVisible();
    await page.getByRole("button", { name: t("contacts.retry") }).click();
    await expect(page.locator(".poph-contacts__source")).toBeVisible();

    const pickSource = async (label: string) => {
        await page.locator(".poph-contacts__source").click();
        const dialog = page.getByRole("dialog", { name: t("contacts.chooseSource") });
        await dialog.getByRole("button").filter({ hasText: label }).click();
    };

    await pickSource("Empty Never");
    await expect(page.getByText(t("contacts.emptyChannelTitle"))).toBeVisible();
    await expect(page.getByText(t("contacts.emptyChannel"))).toBeVisible();

    await pickSource("Empty Synced");
    await expect(page.getByText(t("contacts.emptySyncedChannel"))).toBeVisible();

    await pickSource("Syncing Line");
    await expect(page.getByText(t("contacts.syncing"))).toBeVisible();
    await expect(page.getByText(t("contacts.syncingHint"))).toBeVisible();

    await pickSource("Legacy Line");
    await expect(page.getByText(t("contacts.disconnectedTitle"))).toBeVisible();
    await expect(page.getByText(t("contacts.disconnectedHint"))).toBeVisible();

    await pickSource("Unnamed Line");
    await expect(page.getByText(t("contacts.manyUnnamedTitle"))).toBeVisible();
    await expect(page.getByText(t("contacts.manyUnnamed"))).toBeVisible();

    const searchInput = emptyOrg.screen.searchBox();
    await searchInput.fill("no-match-xyz");
    await expect(page.getByText(t("contacts.noResultsTitle"))).toBeVisible();
    const cancelRule = await page.evaluate(() => {
        for (const sheet of Array.from(document.styleSheets)) {
            let rules: CSSRuleList;
            try {
                rules = sheet.cssRules;
            } catch {
                continue;
            }
            for (const rule of Array.from(rules)) {
                if (
                    rule instanceof CSSStyleRule &&
                    rule.selectorText.includes("-webkit-search-cancel-button") &&
                    rule.selectorText.includes(".poph-contacts")
                ) {
                    return {
                        display: rule.style.display,
                        appearance: rule.style.getPropertyValue("-webkit-appearance"),
                    };
                }
            }
        }
        return null;
    });
    expect(cancelRule).toEqual({ display: "none", appearance: "none" });
    const clearButtons = page.locator(".poph-contacts__search button");
    await expect(clearButtons).toHaveCount(1);
    await clearButtons.first().click();
    await expect(searchInput).toHaveValue("");
    await expect(page.getByText(t("contacts.manyUnnamedTitle"))).toBeVisible();

    const offline = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id, {
        scenario: { orgListMode: "offline" },
    });
    await expect(offline.page.getByText(t("contacts.offline"))).toBeVisible();
    await expect(offline.page.getByText(t("contacts.offlineHint"))).toBeVisible();

    const errored = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id, {
        scenario: { orgListMode: "error" },
    });
    await expect(errored.page.getByText(t("contacts.loadErrorTitle"))).toBeVisible();
    await expect(errored.page.getByRole("button", { name: t("contacts.retry") })).toBeVisible();
});

test("[CUX-05-MODAL-DETAILS] channel contacts modal and contact details hierarchy", async ({
    harness,
    org,
    loginAs,
    prefs,
}, testInfo) => {
    const channelContacts = buildCuxContacts();
    const { page, screen } = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id, {
        scenario: {
            channelItems: { [CUX_SOURCE_IDS.salesWa]: channelContacts },
        },
    });
    await screen.openRow("Alice Novak");
    const modal = page.getByRole("dialog", { name: "Alice Novak" });
    await expect(modal).toBeVisible();
    await expect(modal.locator(".poph-contact-details__name")).toHaveText("Alice Novak");
    await expect(modal.locator(".poph-contact-details__phone-value")).toHaveText("+55 (11) 91111-0001");

    const identityBox = await modal.locator(".poph-contact-details__identity").boundingBox();
    const actionsBox = await modal.locator(".poph-contact-details__actions").boundingBox();
    const originsBox = await modal.getByRole("heading", { name: t("contacts.origins") }).boundingBox();
    const infoBox = await modal.getByRole("heading", { name: t("contacts.information") }).boundingBox();
    const recentBox = await modal
        .getByRole("heading", { name: t("contacts.recentConversations") })
        .boundingBox();
    if (!identityBox || !actionsBox || !originsBox || !infoBox || !recentBox) {
        throw new Error("missing contact detail hierarchy section bounding box");
    }
    expect(identityBox.y).toBeLessThan(actionsBox.y);
    expect(actionsBox.y).toBeLessThan(originsBox.y);
    expect(originsBox.y).toBeLessThan(infoBox.y);
    expect(infoBox.y).toBeLessThan(recentBox.y);

    await expect(modal.locator("a[href='https://example.invalid/alice']")).toBeVisible();
    await expect(modal.locator(".poph-contact-details__conversation")).toHaveCount(2);

    await saveEvidenceScreenshot(page, "console-details-dark-en-US.png", async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });

    await modal.getByRole("button", { name: t("contacts.closeDialog") }).click();

    const escapedOrg = org.id.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    await page.route(
        new RegExp(`/admin/v1/orgs/${escapedOrg}/agents(?:\\?.*)?$`),
        async (route) => {
            if (route.request().method() !== "GET") {
                await route.continue();
                return;
            }
            await route.fulfill({
                status: 200,
                contentType: "application/json",
                body: JSON.stringify({
                    items: [
                        {
                            id: "agt_cux",
                            org_id: org.id,
                            name: "Support Bot",
                            slug: "support-bot",
                            description: "",
                            status: "active",
                            default_department_id: null,
                            human_handoff_department_id: null,
                            version: 1,
                            created_at: 1,
                            updated_at: 1,
                        },
                    ],
                    next_cursor: null,
                }),
            });
        },
    );
    await page.route(
        new RegExp(`/admin/v1/orgs/${escapedOrg}/integrations(?:\\?.*)?$`),
        async (route) => {
            if (route.request().method() !== "GET") {
                await route.continue();
                return;
            }
            await route.fulfill({
                status: 200,
                contentType: "application/json",
                body: JSON.stringify({
                    items: [
                        {
                            id: CUX_SOURCE_IDS.salesWa,
                            agent_id: "agt_cux",
                            kind: "whatsapp",
                            status: "active",
                            connection_state: "connected",
                            label: "Sales Line",
                            has_secret: true,
                            configuration: { phone: "5511912345678", evolution_instance_name: "cux-sales" },
                            version: 1,
                        },
                    ],
                    next_cursor: null,
                }),
            });
        },
    );
    await page.goto(`${harness.baseUrl}/orgs/${encodeURIComponent(org.id)}/channels`);
    const contactsButton = page.getByRole("button", { name: t("contacts.title"), exact: true }).first();
    await expect(contactsButton).toBeVisible({ timeout: 30_000 });
    await contactsButton.click();
    const dirModal = page.getByRole("dialog", {
        name: t("contacts.modalTitle", { channel: "Sales Line" }),
    });
    await expect(dirModal).toBeVisible();
    await expect(dirModal.getByTestId("contacts-letter-index")).toBeVisible();
    const dirLetters = await dirModal
        .getByTestId("contacts-letter-index")
        .locator("[data-letter]")
        .evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-letter")));
    expect(dirLetters[0]).toBe("#");
    await dirModal.locator("[data-contact-id='ct_cux_alice']").click();
    await expect(dirModal.locator(".poph-contact-details__name")).toHaveText("Alice Novak");
    await saveEvidenceScreenshot(page, "console-channel-modal-dark-en-US.png", async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });
});

test("[CUX-06-ACTIVE-CONTACT] contact detail opens the new conversation modal with the contact preselected and no message field", async ({
    api,
    harness,
    sink,
    org,
    loginAs,
}) => {
    const channel = await seedCompanyChannel(api, harness, sink, org, [OPERATOR_ACTOR]);
    const digits = fictionalDigits(206);
    await sink.inbound.text(channel.instance, {
        jid: fictionalJid(digits),
        pushName: "Dana Profile",
        text: "cux06 hello",
    });
    await waitForOrgContact(api, org, digits);

    const context = await loginAs("operator");
    const page = await context.newPage();
    const screen = new ContactsScreenPage(page, harness.baseUrl);
    await screen.goto(org.id);
    await screen.openRow("Dana Profile");
    await screen.expectDetails("Dana Profile");
    await screen.openNewConversation();

    const dialog = page.getByRole("dialog", { name: t("activeContact.title") });
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await expect(dialog.getByRole("button", { name: t("activeContact.change") })).toBeVisible({
        timeout: 30_000,
    });
    await expect(dialog.getByText("Dana Profile").first()).toBeVisible({ timeout: 15_000 });
    await expect(dialog.getByRole("button", { name: t("activeContact.takeover") })).toBeVisible({
        timeout: 30_000,
    });
    await expect(
        dialog.getByRole("button", { name: t("activeContact.separate") }),
    ).toBeVisible();
    await expect(dialog.getByRole("textbox", { name: t("contacts.messageLabel") })).toHaveCount(0);
    await expect(dialog.getByRole("button", { name: t("contacts.send") })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden({ timeout: 15_000 });
});

test("[CUX-07-THEMES-LOCALES-NARROW] dark/light, en-US/pt-BR and 390px zero overflow", async ({
    harness,
    org,
    loginAs,
    prefs,
}, testInfo) => {
    const cases: Array<{
        theme: "dark" | "light";
        locale: "en-US" | "pt-BR";
        viewport: { width: number; height: number };
        shot: string;
    }> = [
        { theme: "dark", locale: "en-US", viewport: { width: 1440, height: 900 }, shot: "console-list-dark-en-US.png" },
        { theme: "light", locale: "en-US", viewport: { width: 1440, height: 900 }, shot: "console-list-light-en-US.png" },
        { theme: "dark", locale: "pt-BR", viewport: { width: 1440, height: 900 }, shot: "console-list-dark-pt-BR.png" },
        { theme: "light", locale: "pt-BR", viewport: { width: 390, height: 844 }, shot: "console-list-light-pt-BR-narrow.png" },
    ];

    for (const item of cases) {
        const { page, screen } = await openSyntheticContactsPage(loginAs, prefs, harness.baseUrl, org.id, {
            theme: item.theme,
            locale: item.locale,
            viewport: item.viewport,
        });
        await screen.expectRow("Alice Novak");
        await expect
            .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")))
            .toBe(item.theme);

        const title = item.locale === "pt-BR" ? tPt("contacts.title") : t("contacts.title");
        await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();

        const hasOverflow = await page.evaluate(
            () => document.documentElement.scrollWidth > window.innerWidth,
        );
        expect(hasOverflow, `${item.theme} ${item.locale} ${item.viewport.width}`).toBe(false);

        await saveEvidenceScreenshot(page, item.shot, async (name, body) => {
            await testInfo.attach(name, { body, contentType: "image/png" });
        });

        await page.locator(".poph-contacts__source").click();
        const pickerLabel = item.locale === "pt-BR" ? tPt("contacts.chooseSource") : t("contacts.chooseSource");
        await expect(page.getByRole("dialog", { name: pickerLabel })).toBeVisible();
        const pickerOverflow = await page.evaluate(
            () => document.documentElement.scrollWidth > window.innerWidth,
        );
        expect(pickerOverflow, `picker ${item.theme} ${item.locale}`).toBe(false);
        await page.keyboard.press("Escape");

        await page.context().close();
    }
});
