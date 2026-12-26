import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import {
    fictionalDigits,
    fictionalJid,
    requestSync,
    seedCompanyChannel,
    setSinkContacts,
    snapshotContact,
    waitForChannelContact,
    waitForOrgContact,
} from "../../../console/playwright/fixtures/contacts";

const OPERATOR_ACTOR = "user:usr_e2e_operator";
const LOAD_TIMEOUT = 30_000;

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

    const marker = `CTT17 mobile first message ${Date.now()}`;
    await page.getByTestId("contact-new-conversation").click();
    await expect(page.getByTestId("contact-start-conversation")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("start-conversation-text-input").fill(marker);
    await page.getByTestId("start-conversation-send").click();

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
