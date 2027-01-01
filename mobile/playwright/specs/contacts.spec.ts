import type { Page } from "@playwright/test";
import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import {
    CUX_NOW,
    CUX_PRIVATE_LABEL_GUARD,
    CUX_SOURCE_IDS,
    buildCuxChannelOptions,
    buildCuxContacts,
    buildCuxSources,
    buildCuxUnnamedContacts,
    fictionalDigits,
    fictionalJid,
    installSyntheticContactsRoutes,
    requestSync,
    saveEvidenceScreenshot,
    seedCompanyChannel,
    setSinkContacts,
    snapshotContact,
    waitForChannelContact,
    waitForOrgContact,
    type SyntheticContactsScenario,
} from "../../../console/playwright/fixtures/contacts";
import { t, tPt } from "../../../console/playwright/fixtures/i18n";

const OPERATOR_ACTOR = "user:usr_e2e_operator";
const LOAD_TIMEOUT = 30_000;

async function openSyntheticMobileContacts(
    page: Page,
    org: { id: string; name: string; tenant: string },
    openMobile: (path?: string) => Promise<void>,
    options: {
        theme: "dark" | "light";
        locale?: "en-US" | "pt-BR";
        scenario?: SyntheticContactsScenario;
        path?: string;
    },
): Promise<void> {
    const run = readRunJson(e2eOutDir());
    if (typeof run.bridgeUrl !== "string") {
        throw new Error("the e2e bridge address is missing");
    }
    await page.context().addInitScript(
        (prefs: { theme: string; locale: string }) => {
            window.localStorage.setItem("poph-console.theme", prefs.theme);
            window.localStorage.setItem("poph-console.locale", prefs.locale);
        },
        { theme: options.theme, locale: options.locale ?? "en-US" },
    );
    await installAuthRoutes(
        page.context(),
        {
            sub: "usr_e2e_operator",
            name: "E2E Operator",
            email: "operator@e2e.invalid",
            organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
        },
        run.bridgeUrl,
    );
    await installSyntheticContactsRoutes(page, org.id, options.scenario ?? {});
    await openMobile(options.path ?? `/orgs/${encodeURIComponent(org.id)}/contacts`);
}

test("[CTT17-MOBILE] org contact opens details and starts a conversation", async ({
    page,
    api,
    harness,
    sink,
    org,
    openMobile,
}) => {
    const channel = await seedCompanyChannel(api, harness, sink, org, [OPERATOR_ACTOR]);
    const digits = fictionalDigits(301);
    const startDigits = fictionalDigits(302);

    await setSinkContacts(sink, channel.instance, [
        snapshotContact(startDigits, "Mobile Bruno Profile"),
    ]);
    await requestSync(api, org.token, org.id, channel.integrationId);
    const startContact = await waitForChannelContact(
        api,
        org,
        channel.integrationId,
        startDigits,
    );

    await sink.inbound.text(channel.instance, {
        jid: fictionalJid(digits),
        pushName: "Mobile Carla Profile",
        text: "Hello from the mobile contacts fixture",
    });
    const contact = await waitForOrgContact(api, org, digits);

    const run = readRunJson(e2eOutDir());
    if (typeof run.bridgeUrl !== "string") {
        throw new Error("the e2e bridge address is missing");
    }
    await installAuthRoutes(
        page.context(),
        {
            sub: "usr_e2e_operator",
            name: "E2E Operator",
            email: "operator@e2e.invalid",
            organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
        },
        run.bridgeUrl,
    );

    await openMobile(`/orgs/${encodeURIComponent(org.id)}/contacts`);
    await expect(page.getByTestId("contacts-list")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`contact-row-${contact.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    await page.getByTestId(`contact-row-${contact.id}`).click();
    await expect(page.getByTestId("contact-details")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("contact-detail-name")).toContainText("Mobile Carla", {
        timeout: LOAD_TIMEOUT,
    });

    await page.getByTestId("contact-details-back").click();
    await expect(page.getByTestId("contacts-list")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("contacts-source-button").click();
    await expect(page.getByTestId("contacts-source-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId(`source-option-${channel.integrationId}`).click();
    await expect(page.getByTestId(`contact-row-${startContact.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId(`contact-row-${startContact.id}`).click();
    await expect(page.getByTestId("contact-details")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("contact-detail-name")).toContainText("Mobile Bruno", {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("contact-details-back").click();
    await expect(page.getByTestId("contacts-list")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("contacts-source-button").click();
    await expect(page.getByTestId("contacts-source-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("source-option-org").click();
    await expect(page.getByTestId(`contact-row-${contact.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId(`contact-row-${contact.id}`).click();
    await expect(page.getByTestId("contact-details")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("contact-detail-name")).toContainText("Mobile Carla", {
        timeout: LOAD_TIMEOUT,
    });

    const marker = `CTT17 mobile first message ${Date.now()}`;
    await page.getByTestId("contact-new-conversation").click();
    const sheet = page.getByTestId("active-contact-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(sheet).toContainText(t("activeContact.title"));
    const existingCard = page.getByTestId("active-contact-existing-card");
    await expect(existingCard).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(existingCard).toContainText("Mobile Carla Profile");
    await expect(page.getByTestId("active-contact-existing-primary")).toContainText(
        t("activeContact.takeover"),
    );
    await page.getByTestId("active-contact-existing-primary").click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${encodeURIComponent(org.id)}/inbox/[^/]+$`));
    await expect(page.getByTestId("conversation-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("conversation-composer-input").fill(marker);
    await page.getByTestId("conversation-composer-send").click();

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
});

test("[CUX-MOBILE-LIST-SOURCE] grouped source sheet, origins, # + A-Z rail and privacy", async ({
    page,
    org,
    openMobile,
}, testInfo) => {
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await openSyntheticMobileContacts(page, org, openMobile, { theme });

    await expect(page.getByTestId("contacts-list")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("contact-origin-ct_cux_alice")).toContainText("WhatsApp");
    await expect(page.getByTestId("contact-origin-ct_cux_alice")).toContainText("Sales Line");
    await expect(page.getByText("+2")).toBeVisible();
    await expect(page.getByTestId("contact-origin-ct_cux_alvaro")).toContainText(
        `${t("contacts.integrationUnknown")} \u00b7 Inbox Mail`,
    );
    await expect(page.getByTestId("contact-origin-ct_cux_sym")).toHaveText(t("contacts.noOrigins"));
    await expect(page.getByTestId("contact-origin-ct_cux_zara")).not.toContainText(
        CUX_PRIVATE_LABEL_GUARD,
    );

    await expect(page.getByTestId("letter-index-#")).toBeVisible();
    const stripLetters = await page
        .getByTestId("letter-index-strip")
        .locator("[data-testid^='letter-index-']")
        .evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-testid")));
    expect(stripLetters[0]).toBe("letter-index-#");

    const hasOverflow = await page.evaluate(
        () => document.documentElement.scrollWidth > window.innerWidth,
    );
    expect(hasOverflow).toBe(false);

    await saveEvidenceScreenshot(page, `mobile-list-${theme}-en-US.png`, async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });

    await page.getByTestId("contacts-source-button").click();
    const sheet = page.getByTestId("contacts-source-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(sheet).toContainText(t("contacts.organizationGroup"));
    await expect(sheet).toContainText(t("contacts.channelsGroup"));
    await expect(sheet).toContainText("+55 (11) 91234-5678");
    await expect(sheet).toContainText(t("contacts.assistantNamed", { name: "Support Bot" }));
    await expect(sheet).toContainText(t("contacts.connected"));
    await expect(sheet).toContainText(t("contacts.personalOption"));
    await expect(sheet).toContainText(t("contacts.ownerUnknown"));
    await expect(sheet).not.toContainText(CUX_PRIVATE_LABEL_GUARD);

    await saveEvidenceScreenshot(page, `mobile-source-sheet-${theme}-en-US.png`, async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });
});

test("[CUX-MOBILE-STATES] empty, syncing, disconnected, unnamed, offline, error and sources retry", async ({
    page,
    org,
    openMobile,
}, testInfo) => {
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    const sources = [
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

    await openSyntheticMobileContacts(page, org, openMobile, {
        theme,
        scenario: {
            sources,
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

    await expect(page.getByTestId("contacts-empty-org")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("contacts-source-button").click();
    await expect(page.getByText(t("contacts.sourcesError"))).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByRole("button", { name: t("contacts.retry") }).click();
    await expect(page.getByTestId(`source-option-${CUX_SOURCE_IDS.emptyNever}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    await page.getByTestId(`source-option-${CUX_SOURCE_IDS.emptyNever}`).click();
    await expect(page.getByTestId("contacts-empty-channel")).toContainText(
        t("contacts.emptyChannel"),
    );

    await page.getByTestId("contacts-source-button").click();
    await page.getByTestId(`source-option-${CUX_SOURCE_IDS.emptySynced}`).click();
    await expect(page.getByTestId("contacts-empty-channel")).toContainText(
        t("contacts.emptySyncedChannel"),
    );

    await page.getByTestId("contacts-source-button").click();
    await page.getByTestId(`source-option-${CUX_SOURCE_IDS.syncing}`).click();
    await expect(page.getByTestId("contacts-syncing")).toContainText(t("contacts.syncingTitle"));

    await page.getByTestId("contacts-source-button").click();
    await page.getByTestId(`source-option-${CUX_SOURCE_IDS.disconnectedWa}`).click();
    await expect(page.getByTestId("contacts-empty-channel")).toContainText(
        t("contacts.disconnectedTitle"),
    );

    await page.getByTestId("contacts-source-button").click();
    await page.getByTestId(`source-option-${CUX_SOURCE_IDS.manyUnnamed}`).click();
    await expect(page.getByTestId("contacts-unnamed")).toContainText(
        t("contacts.manyUnnamedTitle"),
    );

    await page.getByTestId("contacts-search-input").fill("no-match-xyz");
    await expect(page.getByTestId("contacts-no-results")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("contacts-clear-search").click();
    await expect(page.getByTestId("contacts-search-input")).toHaveValue("");

    await openSyntheticMobileContacts(page, org, openMobile, {
        theme,
        scenario: { orgListMode: "offline" },
    });
    await expect(page.getByTestId("contacts-error")).toContainText(t("contacts.offline"), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("contacts-error")).toContainText(t("contacts.offlineHint"));

    await openSyntheticMobileContacts(page, org, openMobile, {
        theme,
        scenario: { orgListMode: "error" },
    });
    await expect(page.getByTestId("contacts-error")).toContainText(t("contacts.loadErrorTitle"), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("contacts-retry")).toBeVisible();
});

test("[CUX-MOBILE-DETAILS-START] details hierarchy, rich channels and pt-BR locale", async ({
    page,
    org,
    openMobile,
}, testInfo) => {
    const theme = testInfo.project.name === "mobile-light" ? "light" : "dark";
    await openSyntheticMobileContacts(page, org, openMobile, {
        theme,
        locale: "pt-BR",
        scenario: {
            orgItems: buildCuxContacts(),
            channelsByContact: {
                ct_cux_alice: buildCuxChannelOptions(),
            },
        },
        path: `/orgs/${encodeURIComponent(org.id)}/contacts/ct_cux_alice`,
    });

    await expect(page.getByTestId("contact-details")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("contact-detail-name")).toHaveText("Alice Novak");
    await expect(page.getByTestId("contact-detail-phone")).toHaveText("+55 (11) 91111-0001");

    const heroBox = await page.getByTestId("contact-hero").boundingBox();
    const channelsBox = await page.getByTestId("contact-channels").boundingBox();
    const aboutBox = await page.getByTestId("contact-about").boundingBox();
    const recentBox = await page.getByTestId("contact-recent").boundingBox();
    if (!heroBox || !channelsBox || !aboutBox || !recentBox) {
        throw new Error("missing mobile contact details bounding box");
    }
    expect(heroBox.y).toBeLessThan(channelsBox.y);
    expect(channelsBox.y).toBeLessThan(aboutBox.y);
    expect(aboutBox.y).toBeLessThan(recentBox.y);

    await expect(page.getByTestId("contact-channels")).toContainText(tPt("contacts.origins"));
    await expect(page.getByTestId("contact-about")).toContainText(tPt("contacts.information"));
    await expect(page.getByTestId("contact-recent")).toContainText(
        tPt("contacts.recentConversations"),
    );

    await saveEvidenceScreenshot(page, `mobile-details-${theme}-pt-BR.png`, async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });

    await page.getByTestId("contact-new-conversation").click();
    const sheet = page.getByTestId("active-contact-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(sheet).toContainText(tPt("activeContact.title"));
    await expect(sheet).toContainText("Alice Novak");
    await expect(page.getByTestId("active-contact-change-target")).toBeVisible();
    await expect(page.getByTestId("active-contact-banner-not_found")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-banner-not_found")).toContainText(
        tPt("activeContact.errorNotFound"),
    );

    await saveEvidenceScreenshot(page, `mobile-active-sheet-${theme}-pt-BR.png`, async (name, body) => {
        await testInfo.attach(name, { body, contentType: "image/png" });
    });
});
