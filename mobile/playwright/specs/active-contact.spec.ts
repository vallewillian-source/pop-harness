import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import type { BrowserContext, Page, Response, TestInfo } from "@playwright/test";
import { expect, test } from "../fixtures/app";
import type { AuthRoutesHandle, AuthStubSeed } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import {
    setSinkUnknownNumbers,
    waitForOrgContact,
} from "../../../console/playwright/fixtures/contacts";
import { t } from "../../../console/playwright/fixtures/i18n";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ReactivityActorData,
    type ReactivityOrg,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";
import { startSseRecorder } from "../../../console/playwright/harness/sse-recorder";
import type { IdentityClient, SinkClient } from "../../../console/playwright/fixtures/index";

const LOAD_TIMEOUT = 30_000;
const BADGE_TIMEOUT = 20_000;

type Theme = "dark" | "light";

type WorldSetup = {
    world: ReactivityWorld;
    run: ReturnType<typeof readRunJson>;
};

type InstallAuth = (context: BrowserContext, seed: AuthStubSeed) => Promise<AuthRoutesHandle>;

function themeOf(testInfo: TestInfo): Theme {
    return testInfo.project.name === "mobile-light" ? "light" : "dark";
}

function roleFor(actor: ReactivityActorData): string {
    return actor.role === "manager" ? "manager" : "operator";
}

async function setupWorld(
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
): Promise<WorldSetup> {
    const run = readRunJson(e2eOutDir());
    if (run.bridgeUrl === undefined || run.sink === undefined) {
        throw new Error("the e2e run record has no bridge or evolution sink");
    }
    const world = await createReactivityWorld({
        baseUrl: harness.baseUrl,
        globalToken: harness.globalToken,
        api,
        mint: (user, extra) => identity.mint(user, extra),
        bridgeUrl: run.bridgeUrl,
        sinkUrl: run.sink.url,
    });
    return { world, run };
}

async function prepareContext(
    context: BrowserContext,
    installAuth: InstallAuth,
    actor: ReactivityActorData,
    org: ReactivityOrg,
    theme: Theme,
): Promise<void> {
    await context.addInitScript(
        (prefs: { theme: string }) => {
            window.localStorage.setItem("poph-console.theme", prefs.theme);
            window.localStorage.setItem("poph-console.locale", "en-US");
        },
        { theme },
    );
    await installAuth(context, {
        sub: actor.sub,
        name: actor.name,
        email: actor.email,
        organizations: [
            { org_id: org.tenant, name: org.name, roles: [roleFor(actor)] },
        ],
    });
}

async function openPath(page: Page, mobileBaseUrl: string, path: string): Promise<void> {
    await page.goto(`${mobileBaseUrl}${path}`);
}

async function waitForInbox(page: Page): Promise<void> {
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

async function openInbox(page: Page, mobileBaseUrl: string, orgId: string): Promise<void> {
    await openPath(page, mobileBaseUrl, `/orgs/${encodeURIComponent(orgId)}/inbox`);
    await waitForInbox(page);
}

async function openSheetFromInbox(page: Page): Promise<void> {
    await expect(page.getByTestId("inbox-new-conversation")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("inbox-new-conversation").click();
    await expect(page.getByTestId("active-contact-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-picker-new-number")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
}

async function closeSheet(page: Page): Promise<void> {
    await page.getByTestId("active-contact-sheet-close").click();
    await expect(page.getByTestId("active-contact-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
}

async function checkResponse(page: Page): Promise<Response> {
    return page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().includes("/active-contact/check"),
        { timeout: LOAD_TIMEOUT },
    );
}

async function chooseNewNumber(page: Page): Promise<void> {
    const row = page.getByTestId("active-contact-picker-new-number");
    if (await row.isVisible().catch(() => false)) {
        await row.click();
    } else {
        await page.getByTestId("active-contact-picker-empty-action").click();
    }
    await expect(page.getByTestId("active-contact-phone-input")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-target-select")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
}

async function typeNumber(page: Page, nationalDigits: string): Promise<void> {
    const input = page.getByTestId("active-contact-phone-input");
    await input.click();
    await input.pressSequentially(nationalDigits, { delay: 10 });
    await expect(input).toHaveValue(/.+/);
}

async function blurForCheck(page: Page): Promise<void> {
    const input = page.getByTestId("active-contact-phone-input");
    await input.evaluate((element) => (element as HTMLElement).blur());
}

async function selectLine(page: Page, integrationId: string): Promise<Response> {
    await expect(page.getByTestId("active-contact-line-select")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("active-contact-line-select").click();
    await expect(page.getByTestId("active-contact-line-list")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const pending = checkResponse(page);
    await page.getByTestId(`active-contact-line-${integrationId}`).click();
    return pending;
}

async function listConversations(
    api: ApiClient,
    token: string,
    orgId: string,
): Promise<Array<Record<string, unknown>>> {
    const page = await api.request<{ items?: Array<Record<string, unknown>> }>(
        "GET",
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/conversations?limit=200`,
        token,
    );
    return page.items ?? [];
}

async function listContactPhones(
    api: ApiClient,
    token: string,
    orgId: string,
): Promise<Array<{ id: string; phone: string }>> {
    const page = await api.request<{
        items?: Array<{ id?: string; phone?: string | null }>;
    }>("GET", `/admin/v1/orgs/${encodeURIComponent(orgId)}/contacts?limit=200`, token);
    return (page.items ?? []).map((item) => ({
        id: String(item.id ?? ""),
        phone: String(item.phone ?? "").replace(/\D/g, ""),
    }));
}

async function conversationDetail(
    api: ApiClient,
    token: string,
    orgId: string,
    conversationId: string,
): Promise<Record<string, unknown>> {
    return api.request<Record<string, unknown>>(
        "GET",
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/conversations/${encodeURIComponent(conversationId)}`,
        token,
    );
}

function conversationIdFromUrl(page: Page): string {
    const parts = new URL(page.url()).pathname.split("/").filter(Boolean);
    return decodeURIComponent(parts[parts.length - 1] ?? "");
}

async function expectNoOverflow(page: Page): Promise<void> {
    const overflow = await page.evaluate(() => {
        const root = document.documentElement;
        return {
            scrollWidth: root.scrollWidth,
            innerWidth: window.innerWidth,
            bodyScrollWidth: document.body.scrollWidth,
        };
    });
    expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.innerWidth);
    expect(overflow.bodyScrollWidth).toBeLessThanOrEqual(overflow.innerWidth);
}

async function capture(
    page: Page,
    testInfo: TestInfo,
    name: string,
): Promise<void> {
    const dir = process.env.POPH_E2E_CAPTURE_DIR ?? "";
    const file =
        dir === "" ? testInfo.outputPath(name) : join(dir, `${testInfo.project.name}-${name}`);
    if (dir !== "") {
        mkdirSync(dirname(file), { recursive: true });
    }
    const body = await page.screenshot({ path: file });
    await testInfo.attach(name, { body, contentType: "image/png" });
}

async function sendCount(sink: SinkClient, instance: string): Promise<number> {
    const records = await sink.outbound(instance);
    return records.filter((record) => record.kind === "sendText" || record.kind === "sendMedia")
        .length;
}

test("[CTA24-01] new number opens a personal conversation on the company line and sends nothing", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
    sink,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const lead = world.addContact(`CTA24 New Lead ${world.suffix}`);
    const beforeConversations = await listConversations(api, ana.token, org.id);
    const beforeContacts = await listContactPhones(api, ana.token, org.id);

    await openInbox(page, mobileBaseUrl, org.id);
    await openSheetFromInbox(page);
    await expect(page.getByTestId("active-contact-sheet")).toContainText(
        t("activeContact.title"),
    );
    await chooseNewNumber(page);
    const input = page.getByTestId("active-contact-phone-input");
    await typeNumber(page, lead.phone.slice(2));
    await expect(input).toHaveValue(/\(11\)/);
    const firstCheck = checkResponse(page);
    await blurForCheck(page);
    await firstCheck;
    await selectLine(page, world.integrations.w2.integrationId);
    await expect(page.getByTestId("active-contact-primary")).toBeEnabled({
        timeout: LOAD_TIMEOUT,
    });
    expect(await sendCount(sink, world.integrations.w2.instance)).toBe(0);
    expect(await sendCount(sink, world.integrations.w3.instance)).toBe(0);
    await page.getByTestId("active-contact-primary").click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/internal/line/[^/]+$`));
    const conversationId = conversationIdFromUrl(page);
    expect(conversationId).not.toBe("");
    await expect(page.getByTestId("conversation-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const detail = await conversationDetail(api, ana.token, org.id, conversationId);
    expect(detail["personal"]).toBe(true);
    expect(detail["assignee_id"]).toBe(ana.actorId);
    expect(detail["external_peer"]).toBe(lead.phone);
    expect(detail["integration_id"]).toBe(world.integrations.w2.integrationId);
    const afterConversations = await listConversations(api, ana.token, org.id);
    expect(afterConversations.length).toBe(beforeConversations.length + 1);
    const contacts = await listContactPhones(api, ana.token, org.id);
    expect(contacts.some((item) => item.phone === lead.phone)).toBe(true);
    expect(beforeContacts.some((item) => item.phone === lead.phone)).toBe(false);
    expect(await sendCount(sink, world.integrations.w2.instance)).toBe(0);
    expect(await sendCount(sink, world.integrations.w3.instance)).toBe(0);
    await expectNoOverflow(page);
});

test("[CTA24-02] number without WhatsApp shows the field error and creates nothing", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
    sink,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const lead = world.addContact(`CTA24 Invalid Lead ${world.suffix}`);
    await setSinkUnknownNumbers(sink, world.integrations.w1.instance, [lead.phone]);
    await setSinkUnknownNumbers(sink, world.integrations.w2.instance, [lead.phone]);
    await setSinkUnknownNumbers(sink, world.integrations.w3.instance, [lead.phone]);
    const beforeConversations = await listConversations(api, ana.token, org.id);
    const beforeContacts = await listContactPhones(api, ana.token, org.id);

    await openInbox(page, mobileBaseUrl, org.id);
    await openSheetFromInbox(page);
    await chooseNewNumber(page);
    await typeNumber(page, lead.phone.slice(2));
    const pending = checkResponse(page);
    await blurForCheck(page);
    const response = await pending;
    expect(response.status()).toBe(409);
    await expect(page.getByTestId("active-contact-phone-error")).toHaveText(
        t("activeContact.errorNotOnWhatsApp"),
        { timeout: LOAD_TIMEOUT },
    );
    const retryCheck = checkResponse(page);
    await page.getByTestId("active-contact-primary").click();
    const retryResponse = await retryCheck;
    expect(retryResponse.status()).toBe(409);
    await expect(page.getByTestId("active-contact-phone-error")).toHaveText(
        t("activeContact.errorNotOnWhatsApp"),
    );
    await expect(page.getByTestId("active-contact-sheet")).toBeVisible();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: 1_000 })
        .toBe(`/orgs/${org.id}/inbox`);

    const afterConversations = await listConversations(api, ana.token, org.id);
    expect(afterConversations.length).toBe(beforeConversations.length);
    expect(
        afterConversations.some((item) => item["external_peer"] === lead.phone),
    ).toBe(false);
    const contacts = await listContactPhones(api, ana.token, org.id);
    expect(contacts.some((item) => item.phone === lead.phone)).toBe(false);
    expect(beforeContacts.some((item) => item.phone === lead.phone)).toBe(false);
    await expectNoOverflow(page);
});

test("[CTA24-03] reopening an existing department conversation keeps it and takes it over", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
    sink,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const contact = world.addContact(`CTA24 Reopen Lead ${world.suffix}`);
    const inboundText = `CTA24 inbound ${world.suffix}`;
    await world.inbound("w2", contact, { text: inboundText });
    let existingId = "";
    await expect
        .poll(
            async () => {
                try {
                    const found = await world.findConversation(contact, { line: "w2" });
                    existingId = found?.id ?? "";
                    return existingId;
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    const e2eOrg = { ...org, token: ana.token, api };
    const orgContact = await waitForOrgContact(api, e2eOrg, contact.phone);
    const beforeConversations = await listConversations(api, ana.token, org.id);

    await openInbox(page, mobileBaseUrl, org.id);
    await openSheetFromInbox(page);
    const item = page.getByTestId(`active-contact-picker-item-contact-${orgContact.id}`);
    await expect(item).toBeVisible({ timeout: LOAD_TIMEOUT });
    const pending = checkResponse(page);
    await item.click();
    await pending;
    const card = page.getByTestId("active-contact-existing-card");
    await expect(card).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(card).toContainText(contact.name);
    await expect(card).toContainText(world.departments.d1.name);
    await expect(page.getByTestId("active-contact-existing-primary")).toBeEnabled({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("active-contact-existing-primary").click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/inbox/${existingId}`);
    await expect(page.getByTestId("conversation-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const detail = await conversationDetail(api, ana.token, org.id, existingId);
    expect(detail["personal"]).toBe(false);
    expect(detail["assignee_id"]).toBe(ana.actorId);
    expect(detail["target_department_id"]).toBe(world.departments.d1.id);
    const afterConversations = await listConversations(api, ana.token, org.id);
    expect(afterConversations.length).toBe(beforeConversations.length);
    expect(
        afterConversations.filter((itemRow) => itemRow["external_peer"] === contact.phone).length,
    ).toBe(1);
    expect(await sendCount(sink, world.integrations.w2.instance)).toBe(0);
    await expectNoOverflow(page);
});

test("[CTA24-04] colleague selection reuses the existing direct conversation", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const bruno = world.actors.b;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const existing = await world.actions.internalCreate("b", ["a"]);
    const beforeList = await world.actions.internalList("a");

    await openInbox(page, mobileBaseUrl, org.id);
    await openSheetFromInbox(page);
    const colleague = page.getByTestId(`active-contact-picker-person-${bruno.actorId}`);
    await expect(colleague).toBeVisible({ timeout: LOAD_TIMEOUT });
    await colleague.click();
    await expect(page.getByTestId("active-contact-colleague-info")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-colleague-info")).toContainText(bruno.name);
    await expect(page.getByTestId("active-contact-field-phone")).toHaveCount(0);
    await expect(page.getByTestId("active-contact-field-destination")).toHaveCount(0);
    const primary = page.getByTestId("active-contact-primary");
    await expect(primary).toContainText(t("activeContact.colleagueOpen"));
    await expect(primary).toBeEnabled({ timeout: LOAD_TIMEOUT });
    await primary.click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/${existing.id}`);
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const afterList = await world.actions.internalList("a");
    expect(afterList.length).toBe(beforeList.length);
    expect(afterList.some((item) => item.id === existing.id)).toBe(true);
    await expectNoOverflow(page);
});

test("[CTA24-05] Ana personal conversation stays private, reopens, redirects the notification link and never appears for Bruno", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
    sink,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const bruno = world.actors.b;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const lead = world.addContact(`CTA24 Private Lead ${world.suffix}`);
    const beforeConversations = await listConversations(api, ana.token, org.id);

    await openInbox(page, mobileBaseUrl, org.id);
    await openSheetFromInbox(page);
    await chooseNewNumber(page);
    await typeNumber(page, lead.phone.slice(2));
    const firstCheck = checkResponse(page);
    await blurForCheck(page);
    await firstCheck;
    await selectLine(page, world.integrations.w2.integrationId);
    await expect(page.getByTestId("active-contact-primary")).toBeEnabled({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("active-contact-primary").click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/internal/line/[^/]+$`));
    const privateId = conversationIdFromUrl(page);
    const privateDetail = await conversationDetail(api, ana.token, org.id, privateId);
    expect(privateDetail["personal"]).toBe(true);
    expect(privateDetail["assignee_id"]).toBe(ana.actorId);
    expect(privateDetail["integration_id"]).toBe(world.integrations.w2.integrationId);
    expect(await sendCount(sink, world.integrations.w2.instance)).toBe(0);

    await openPath(page, mobileBaseUrl, `/orgs/${org.id}/internal`);
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    const personalRow = page.getByTestId(`conversation-row-${privateId}`);
    await expect(personalRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-personal-${privateId}`)).toContainText(
        t("activeContact.personalTag"),
    );

    await openPath(page, mobileBaseUrl, `/orgs/${org.id}/inbox`);
    await waitForInbox(page);
    await expect(page.getByTestId(`conversation-row-${privateId}`)).toHaveCount(0);

    await openSheetFromInbox(page);
    await chooseNewNumber(page);
    await typeNumber(page, lead.phone.slice(2));
    const reopenCheck = checkResponse(page);
    await blurForCheck(page);
    await reopenCheck;
    await selectLine(page, world.integrations.w2.integrationId);
    const existingCard = page.getByTestId("active-contact-existing-card");
    await expect(existingCard).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("active-contact-personal-tag")).toContainText(
        t("activeContact.personalTag"),
    );
    await expect(page.getByTestId("active-contact-existing-separate")).toHaveCount(0);
    await page.getByTestId("active-contact-existing-primary").click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/line/${privateId}`);
    expect((await listConversations(api, ana.token, org.id)).length).toBe(
        beforeConversations.length + 1,
    );

    await openPath(page, mobileBaseUrl, `/orgs/${org.id}/inbox/${privateId}`);
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/line/${privateId}`);
    await expect(page.getByTestId("conversation-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-personal-tag")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const brunoToken = world.tokenFor("b");
    const recorder = await startSseRecorder({
        baseUrl: harness.baseUrl,
        orgId: org.id,
        token: brunoToken,
    });
    await expect.poll(() => recorder.isConnected, { timeout: BADGE_TIMEOUT }).toBe(true);
    const mark = recorder.mark() ?? 0;
    const browser = page.context().browser();
    if (browser === null) {
        throw new Error("the browser is not available for the second actor");
    }
    const brunoContext = await browser.newContext({
        viewport: { width: 390, height: 844 },
        colorScheme: theme,
        isMobile: true,
        hasTouch: true,
        locale: "en-US",
    });
    let brunoId = "";
    try {
        await prepareContext(brunoContext, installAuth, bruno, org, theme);
        const brunoPage = await brunoContext.newPage();
        await openInbox(brunoPage, mobileBaseUrl, org.id);
        await expect(brunoPage.getByTestId(`conversation-row-${privateId}`)).toHaveCount(0);
        await expect(brunoPage.getByText(lead.phone)).toHaveCount(0);
        const brunoVisible = await listConversations(api, brunoToken, org.id);
        expect(brunoVisible.some((item) => item["id"] === privateId)).toBe(false);

        await openSheetFromInbox(brunoPage);
        await chooseNewNumber(brunoPage);
        await typeNumber(brunoPage, lead.phone.slice(2));
        const brunoCheck = checkResponse(brunoPage);
        await blurForCheck(brunoPage);
        const brunoPreview = await brunoCheck;
        expect(brunoPreview.status()).toBe(200);
        const brunoPreviewBody = (await brunoPreview.json()) as Record<string, unknown>;
        expect(brunoPreviewBody["existing"]).toBeNull();
        await expect(brunoPage.getByTestId("active-contact-existing-card")).toHaveCount(0);
        await expect(brunoPage.getByTestId("active-contact-takeover-hint")).toHaveCount(0);
        const brunoLineCheck = await selectLine(brunoPage, world.integrations.w2.integrationId);
        expect(brunoLineCheck.status()).toBe(200);
        const brunoLineBody = (await brunoLineCheck.json()) as Record<string, unknown>;
        expect(brunoLineBody["existing"]).toBeNull();
        await expect(brunoPage.getByTestId("active-contact-existing-card")).toHaveCount(0);
        await expect(brunoPage.getByTestId("active-contact-primary")).toBeEnabled({
            timeout: LOAD_TIMEOUT,
        });
        await brunoPage.getByTestId("active-contact-primary").click();
        await expect
            .poll(() => new URL(brunoPage.url()).pathname, { timeout: LOAD_TIMEOUT })
            .toMatch(new RegExp(`^/orgs/${org.id}/internal/line/[^/]+$`));
        brunoId = conversationIdFromUrl(brunoPage);
        expect(brunoId).not.toBe(privateId);
        const brunoDetail = await conversationDetail(api, brunoToken, org.id, brunoId);
        expect(brunoDetail["personal"]).toBe(true);
        expect(brunoDetail["assignee_id"]).toBe(bruno.actorId);
        expect(brunoDetail["external_peer"]).toBe(lead.phone);

        await openPath(brunoPage, mobileBaseUrl, `/orgs/${org.id}/internal/line/${privateId}`);
        await expect(brunoPage.getByTestId("conversation-screen-error")).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await recorder.noEvent(
            (event) => event.conversation_id === privateId,
            1_500,
            { sinceSeq: mark },
        );
        const brunoAfter = await listConversations(api, brunoToken, org.id);
        expect(brunoAfter.some((item) => item["id"] === brunoId)).toBe(true);
        expect(brunoAfter.some((item) => item["id"] === privateId)).toBe(false);
    } finally {
        await recorder.stop();
        await brunoContext.close();
    }
    const afterConversations = await listConversations(api, ana.token, org.id);
    expect(afterConversations.length).toBe(beforeConversations.length + 1);
    expect(afterConversations.some((item) => item["id"] === privateId)).toBe(true);
    expect(afterConversations.some((item) => item["id"] === brunoId)).toBe(false);
    expect(await sendCount(sink, world.integrations.w2.instance)).toBe(0);
});

test("[CTA24-06] entries, responsive sheet states and captures at 390 and 320 in both themes", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    mobileBaseUrl,
}, testInfo) => {
    const { world } = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const ana = world.actors.a;
    const bruno = world.actors.b;
    const theme = themeOf(testInfo);
    await prepareContext(page.context(), installAuth, ana, org, theme);
    const contact = world.addContact(`CTA24 Capture Lead ${world.suffix}`);
    await world.inbound("w2", contact, { text: `CTA24 capture ${world.suffix}` });
    await expect
        .poll(
            async () => {
                try {
                    return (await world.findConversation(contact, { line: "w2" }))?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    const e2eOrg = { ...org, token: ana.token, api };
    await waitForOrgContact(api, e2eOrg, contact.phone);

    await openInbox(page, mobileBaseUrl, org.id);
    await expect(page.getByTestId("tab-contacts")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await openSheetFromInbox(page);
    await expect(page.getByTestId("active-contact-sheet")).toContainText(
        t("activeContact.title"),
    );
    await expect(page.getByTestId("active-contact-sheet-close")).toBeVisible();
    await closeSheet(page);

    await page.getByTestId("tab-internal").click();
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-new-conversation").click();
    await expect(page.getByTestId("active-contact-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-picker-new-number")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await closeSheet(page);

    await page.getByTestId("tab-contacts").click();
    await expect(page.getByTestId("contacts-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("contacts-new-conversation").click();
    await expect(page.getByTestId("active-contact-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-picker-new-number")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await closeSheet(page);

    await page.getByTestId("tab-inbox").click();
    await waitForInbox(page);
    const viewports = [
        { width: 390, height: 844 },
        { width: 320, height: 640 },
    ] as const;
    for (const viewport of viewports) {
        await page.setViewportSize(viewport);
        await openSheetFromInbox(page);
        const size = `${viewport.width}x${viewport.height}`;
        await expectNoOverflow(page);
        await capture(page, testInfo, `sheet-picker-${theme}-${size}.png`);

        await chooseNewNumber(page);
        await typeNumber(page, contact.phone.slice(2));
        await expectNoOverflow(page);
        await capture(page, testInfo, `sheet-phone-${theme}-${size}.png`);

        const pending = checkResponse(page);
        await blurForCheck(page);
        await pending;
        await expect(page.getByTestId("active-contact-existing-card")).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expectNoOverflow(page);
        await capture(page, testInfo, `sheet-existing-${theme}-${size}.png`);
        await closeSheet(page);

        await openSheetFromInbox(page);
        const colleague = page.getByTestId(`active-contact-picker-person-${bruno.actorId}`);
        await expect(colleague).toBeVisible({ timeout: LOAD_TIMEOUT });
        await colleague.click();
        await expect(page.getByTestId("active-contact-colleague-info")).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expectNoOverflow(page);
        await capture(page, testInfo, `sheet-colleague-${theme}-${size}.png`);
        await closeSheet(page);
    }
});
