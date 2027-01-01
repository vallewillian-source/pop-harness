import { randomBytes, randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { BrowserContext, BrowserContextOptions, Locator, Page } from "@playwright/test";
import {
    expect,
    test,
    uniquePart,
    userForRole,
    type E2eFixtures,
    type E2eOrg,
    type SinkClient,
} from "../fixtures";
import { e2eOutDir } from "../fixtures/bridge";
import {
    fictionalDigits,
    fictionalJid,
    requestSync,
    setSinkContacts,
    snapshotContact,
    waitForChannelContact,
    waitForOrgContact,
} from "../fixtures/contacts";
import { t } from "../fixtures/i18n";
import {
    addDepartmentMembers,
    clearNumberCheckFailures,
    connectLine,
    createOwnersOrg,
    failNumberCheck,
    listOrgIntegrations,
    pushSinkEndpoint,
    registerPushSubscriptionViaApi,
    seedOwnersAssistant,
    setUnknownNumbers,
    type ConnectedLine,
    type OwnersStack,
} from "../fixtures/owners";
import { startSseRecorder } from "../harness/sse-recorder";
import {
    createDepartment,
    createOrgToken,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { ContactsScreenPage } from "../fixtures/contacts";
import { InternalChatPage } from "../pages/internal-chat";
import { ReactivityPage } from "../pages/reactivity";
import type { E2eUser } from "../stubs/identity";

type UserKey = "ana" | "bruno" | "manager";
type UserRole = "operator" | "manager";

interface ActiveUser {
    key: UserKey;
    role: UserRole;
    sub: string;
    name: string;
    email: string;
    actorId: string;
    token: string;
    user: E2eUser;
}

interface ActiveWorld {
    stack: OwnersStack;
    org: E2eOrg;
    support: JsonRecord;
    sales: JsonRecord;
    users: Record<UserKey, ActiveUser>;
    assistant: JsonRecord | null;
    assistantName: string;
    line: ConnectedLine | null;
    orgToken: string;
}

interface OtherOrg {
    stack: OwnersStack;
    org: E2eOrg;
    user: ActiveUser;
}

type Tools = {
    api: E2eFixtures["api"];
    harness: E2eFixtures["harness"];
    sink: E2eFixtures["sink"];
    identity: E2eFixtures["identity"];
};

interface Session {
    context: BrowserContext;
    page: Page;
    ui: ReactivityPage;
}

function uuidV7(): string {
    const bytes = randomBytes(16);
    const now = BigInt(Date.now());
    bytes[0] = Number((now >> 40n) & 0xffn);
    bytes[1] = Number((now >> 32n) & 0xffn);
    bytes[2] = Number((now >> 24n) & 0xffn);
    bytes[3] = Number((now >> 16n) & 0xffn);
    bytes[4] = Number((now >> 8n) & 0xffn);
    bytes[5] = Number(now & 0xffn);
    bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x70;
    bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
    const hex = bytes.toString("hex");
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function newPersonalDigits(seed: number): string {
    const raw = fictionalDigits(seed);
    return `119${raw.slice(raw.length - 8)}`;
}

function legacyNationalDigits(seed: number): string {
    const raw = fictionalDigits(seed);
    return `11${raw.slice(-8)}`;
}

async function createWorld(
    tools: Tools,
    label: string,
    options: { line?: boolean; assistant?: boolean } = {},
): Promise<ActiveWorld> {
    const { api, harness, sink, identity } = tools;
    const stack: OwnersStack = { baseUrl: harness.baseUrl, globalToken: harness.globalToken, api };
    const { org, department: support } = await createOwnersOrg(stack, label);
    const suffix = uniquePart();
    const sales = await createDepartment(api, org.token, org.id, {
        name: `Sales ${label} ${suffix}`,
    });
    const users = {} as Record<UserKey, ActiveUser>;
    const definitions: Array<{ key: UserKey; role: UserRole; name: string }> = [
        { key: "ana", role: "operator", name: "Ana" },
        { key: "bruno", role: "operator", name: "Bruno" },
        { key: "manager", role: "manager", name: "Manager" },
    ];
    for (const definition of definitions) {
        const sub = `usr_ac_${definition.key}_${suffix}`;
        const user = userForRole(definition.role, org.tenant, {
            sub,
            name: definition.name,
            email: `${definition.key}.${suffix}@e2e.invalid`,
            roles: [definition.role],
        });
        const token = await identity.mint(user, {
            org_id: org.tenant,
            roles: [definition.role],
        });
        users[definition.key] = {
            key: definition.key,
            role: definition.role,
            sub,
            name: definition.name,
            email: user.email,
            actorId: `user:${sub}`,
            token,
            user,
        };
    }
    await setDepartmentMembers(api, org.token, org.id, String(support.id), [users.ana.actorId]);
    await setDepartmentMembers(api, org.token, org.id, String(sales.id), [users.bruno.actorId]);
    for (const user of Object.values(users)) {
        await api.request("GET", `/admin/v1/orgs/${org.id}/members?limit=200`, user.token);
    }
    let assistant: JsonRecord | null = null;
    let line: ConnectedLine | null = null;
    if (options.line !== false) {
        let agentId: string | undefined;
        let departmentId: string | undefined;
        if (options.assistant !== false) {
            assistant = await seedOwnersAssistant(stack, org, String(support.id), label);
            agentId = String(assistant.id);
        } else {
            departmentId = String(support.id);
        }
        line = await connectLine(stack, org, sink, {
            label: `ac-${label}`,
            ...(agentId === undefined ? {} : { agentId }),
            ...(departmentId === undefined ? {} : { departmentId }),
        });
    }
    const tokenResponse = await createOrgToken(api, org.token, org.id, {
        label: `ac-${label}-token`,
    });
    return {
        stack,
        org,
        support,
        sales,
        users,
        assistant,
        assistantName: assistant === null ? "" : String(assistant.name),
        line,
        orgToken: tokenResponse.value,
    };
}

async function createOtherOrg(tools: Tools, label: string): Promise<OtherOrg> {
    const { api, harness, sink, identity } = tools;
    const stack: OwnersStack = { baseUrl: harness.baseUrl, globalToken: harness.globalToken, api };
    const { org, department } = await createOwnersOrg(stack, label);
    const suffix = uniquePart();
    const sub = `usr_ac_carla_${suffix}`;
    const user = userForRole("operator", org.tenant, {
        sub,
        name: "Carla",
        email: `carla.${suffix}@e2e.invalid`,
        roles: ["operator"],
    });
    const token = await identity.mint(user, { org_id: org.tenant, roles: ["operator"] });
    const active: ActiveUser = {
        key: "ana",
        role: "operator",
        sub,
        name: "Carla",
        email: user.email,
        actorId: `user:${sub}`,
        token,
        user,
    };
    await addDepartmentMembers(stack, org, String(department.id), [active.actorId]);
    await api.request("GET", `/admin/v1/orgs/${org.id}/members?limit=200`, token);
    const assistant = await seedOwnersAssistant(stack, org, String(department.id), `${label}-carla`);
    await connectLine(stack, org, sink, {
        label: `ac-${label}-carla`,
        agentId: String(assistant.id),
    });
    return { stack, org, user: active };
}

async function openSession(
    loginAs: E2eFixtures["loginAs"],
    world: { org: E2eOrg },
    user: ActiveUser,
    options: {
        viewport?: { width: number; height: number };
        theme?: "light" | "dark";
        touch?: boolean;
    } = {},
): Promise<Session> {
    const contextOptions: BrowserContextOptions = {};
    if (options.viewport !== undefined) {
        contextOptions.viewport = options.viewport;
    }
    if (options.touch === true) {
        contextOptions.hasTouch = true;
        contextOptions.isMobile = true;
    }
    const context = await loginAs(
        user.role,
        { sub: user.sub, name: user.name, email: user.email },
        { org: world.org, contextOptions },
    );
    if (options.theme !== undefined) {
        await context.addInitScript((theme: string) => {
            localStorage.setItem("poph-console.theme", theme);
        }, options.theme);
    }
    const page = await context.newPage();
    return { context, page, ui: new ReactivityPage(page) };
}

function modal(page: Page): Locator {
    return page.getByRole("dialog", { name: t("activeContact.title") });
}

async function openFromInbox(page: Page, baseUrl: string, orgId: string): Promise<Locator> {
    await page.goto(`${baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox`);
    await expect(
        page.getByRole("complementary", { name: t("inbox.workspaceListRegion") }),
    ).toBeVisible({ timeout: 30_000 });
    await page
        .locator("button.poph-inbox-head__new")
        .filter({ has: page.locator("svg") })
        .first()
        .click();
    const dialog = modal(page);
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    return dialog;
}

async function openFromInternal(page: Page, baseUrl: string, orgId: string): Promise<Locator> {
    const internal = new InternalChatPage(page, baseUrl);
    await internal.gotoList(orgId);
    await internal.newConversationButton().click();
    const dialog = modal(page);
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    return dialog;
}

async function closeModal(page: Page, dialog: Locator): Promise<void> {
    for (let attempt = 0; attempt < 3; attempt += 1) {
        if (!(await dialog.isVisible().catch(() => false))) break;
        await page.keyboard.press("Escape");
        await page.waitForTimeout(200);
    }
    await expect(dialog).toBeHidden({ timeout: 15_000 });
}

async function openFromContacts(page: Page, baseUrl: string, orgId: string): Promise<Locator> {
    await page.goto(`${baseUrl}/orgs/${encodeURIComponent(orgId)}/contacts`);
    await expect(page.getByPlaceholder(t("contacts.searchPlaceholder"))).toBeVisible({
        timeout: 30_000,
    });
    await page.getByRole("button", { name: t("contacts.newConversation"), exact: true }).click();
    const dialog = modal(page);
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    return dialog;
}

function targetCombobox(dialog: Locator): Locator {
    return dialog.getByRole("combobox", { name: t("activeContact.fieldTarget") });
}

async function openPicker(dialog: Locator): Promise<void> {
    const target = targetCombobox(dialog);
    await target.click();
    await expect(dialog.getByRole("listbox", { name: t("activeContact.fieldTarget") })).toBeVisible({
        timeout: 15_000,
    });
}

async function chooseNewNumber(dialog: Locator): Promise<Locator> {
    await openPicker(dialog);
    const option = dialog.getByRole("option", {
        name: new RegExp(escapeRegExp(t("activeContact.useNewNumber"))),
    });
    await expect(option).toBeVisible({ timeout: 30_000 });
    await option.click();
    const input = dialog.getByRole("textbox", { name: t("activeContact.fieldPhone") });
    await expect(input).toBeVisible({ timeout: 15_000 });
    return input;
}

async function fillPhone(dialog: Locator, digits: string): Promise<Locator> {
    const input = dialog.getByRole("textbox", { name: t("activeContact.fieldPhone") });
    await input.fill(digits);
    await expect(input).toHaveValue(/\d/);
    return input;
}

function openButton(dialog: Locator): Locator {
    return dialog.getByRole("button", { name: t("activeContact.open") });
}

async function chooseDepartment(dialog: Locator, name: string): Promise<void> {
    await dialog
        .getByRole("radio", { name: new RegExp(escapeRegExp(t("activeContact.destinationDepartment"))) })
        .click();
    const select = dialog.getByRole("combobox", {
        name: t("activeContact.destinationDepartment"),
    });
    await expect(select).toBeVisible({ timeout: 15_000 });
    await select.selectOption({ label: name });
}

function existingCard(dialog: Locator): Locator {
    return dialog.locator(".poph-ac__existing");
}

function conversationIdFromUrl(page: Page): string {
    const pathname = new URL(page.url()).pathname;
    const match = /\/inbox\/(?:internal\/line\/)?([^/]+)$/.exec(pathname);
    return match?.[1] ?? "";
}

function conversationRegion(page: Page): Locator {
    return page.getByRole("region", {
        name: t("inbox.workspaceConversationRegion"),
        exact: true,
    });
}

function composerInput(page: Page): Locator {
    return conversationRegion(page).getByRole("textbox", {
        name: t("conversation.composerLabel"),
    });
}

function composerSendButton(page: Page): Locator {
    return conversationRegion(page).locator("form.poph-conv-composer .poph-conv-composer__send");
}

function messageItem(page: Page, text: string): Locator {
    return conversationRegion(page)
        .getByRole("list", { name: t("conversation.historyLabel") })
        .locator("li.poph-conv-msg")
        .filter({ has: page.getByText(text, { exact: true }) });
}

function headerMoreButton(page: Page): Locator {
    return conversationRegion(page)
        .locator(".poph-conv-head")
        .getByRole("button", { name: t("conversation.moreActions") });
}

async function expectConversationOpened(page: Page, _ui?: ReactivityPage): Promise<string> {
    await expect(modal(page)).toBeHidden({ timeout: 30_000 });
    await expect
        .poll(() => conversationIdFromUrl(page), { timeout: 30_000 })
        .not.toBe("");
    await expect(conversationRegion(page)).toBeVisible({ timeout: 30_000 });
    await expect(composerInput(page)).toBeVisible({ timeout: 30_000 });
    await expect(composerInput(page)).toBeFocused({ timeout: 30_000 });
    return conversationIdFromUrl(page);
}

async function httpCall(
    baseUrl: string,
    method: string,
    path: string,
    token: string | null,
    body?: unknown,
    headers: Record<string, string> = {},
): Promise<{ status: number; text: string; json: JsonRecord | null }> {
    const requestHeaders: Record<string, string> = {
        accept: "application/json",
        ...headers,
    };
    if (token !== null && token !== "") {
        requestHeaders.authorization = `Bearer ${token}`;
    }
    const init: RequestInit = {
        method,
        headers: requestHeaders,
        signal: AbortSignal.timeout(30_000),
    };
    if (body !== undefined) {
        requestHeaders["content-type"] = "application/json";
        init.body = JSON.stringify(body);
    }
    const response = await fetch(`${baseUrl}${path}`, init);
    const text = await response.text();
    let json: JsonRecord | null = null;
    if (text !== "") {
        try {
            const parsed = JSON.parse(text) as unknown;
            if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
                json = parsed as JsonRecord;
            }
        } catch {
            json = null;
        }
    }
    return { status: response.status, text, json };
}

async function listConversationsFor(
    tools: Tools,
    org: E2eOrg,
    token: string,
): Promise<Array<JsonRecord & { id: string }>> {
    const page = await tools.api.request<{ items: Array<JsonRecord & { id: string }> }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?limit=200`,
        token,
    );
    return page.items;
}

async function conversationAs(
    world: ActiveWorld,
    conversationId: string,
    token: string,
): Promise<JsonRecord> {
    return world.stack.api.request<JsonRecord>(
        "GET",
        `/admin/v1/orgs/${world.org.id}/conversations/${encodeURIComponent(conversationId)}`,
        token,
    );
}

async function messagesAs(
    world: ActiveWorld,
    conversationId: string,
    token: string,
): Promise<Array<JsonRecord & { direction?: string; origin?: string; text?: string }>> {
    const page = await world.stack.api.request<{
        items: Array<JsonRecord & { direction?: string; origin?: string; text?: string }>;
    }>(
        "GET",
        `/admin/v1/orgs/${world.org.id}/conversations/${encodeURIComponent(conversationId)}/messages?limit=200`,
        token,
    );
    return page.items;
}

async function conversationCountFor(
    tools: Tools,
    org: E2eOrg,
    token: string,
    peerDigits: string,
): Promise<number> {
    const items = await listConversationsFor(tools, org, token);
    return items.filter(
        (item) => String(item.external_peer ?? "").replace(/\D/g, "") === peerDigits,
    ).length;
}

async function contactCount(tools: Tools, org: E2eOrg): Promise<number> {
    const page = await tools.api.request<{ total?: number; items: unknown[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/contacts?limit=200`,
        org.token,
    );
    return typeof page.total === "number" ? page.total : page.items.length;
}

async function waitForIntegrationState(
    world: ActiveWorld,
    integrationId: string,
    predicate: (state: { connection_state?: string }) => boolean,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const items = await listOrgIntegrations(world.stack, world.org);
                const item = items.find((entry) => entry.id === integrationId);
                return item === undefined ? "" : String(item.connection_state ?? "");
            },
            { timeout: 30_000 },
        )
        .toBe("disconnected");
    const items = await listOrgIntegrations(world.stack, world.org);
    const item = items.find((entry) => entry.id === integrationId);
    expect(item).toBeDefined();
    expect(predicate({ connection_state: String(item?.connection_state ?? "") })).toBe(true);
}

async function expectNoOutbound(sink: SinkClient, instance: string): Promise<void> {
    const records = await sink.outbound(instance);
    expect(records.filter((record) => record.kind === "sendText")).toHaveLength(0);
}

test("[ACT-01] the new conversation modal opens from Atendimentos, Interno and Contatos and searches without repeating a person", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act01");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const digits = `55${newPersonalDigits(301)}`;
    const channelOnly = `55${newPersonalDigits(305)}`;
    await setSinkContacts(sink, world.line.instance, [
        snapshotContact(digits, "Channel Person"),
        snapshotContact(channelOnly, "Only Channel"),
    ]);
    await requestSync(api, world.org.token, world.org.id, world.line.integration.id);
    await waitForChannelContact(api, world.org, world.line.integration.id, digits);
    await waitForChannelContact(api, world.org, world.line.integration.id, channelOnly);
    await sink.inbound.text(world.line.instance, {
        jid: fictionalJid(digits),
        pushName: "Channel Person",
        text: "act01 seed message",
    });
    await waitForOrgContact(api, world.org, digits);
    const conversationsBefore = await listConversationsFor(tools, world.org, world.users.ana.token);
    const contactsBefore = await contactCount(tools, world.org);
    const session = await openSession(loginAs, world, world.users.ana);

    const inboxDialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    await openPicker(inboxDialog);
    await expect(
        inboxDialog.getByRole("group", { name: t("activeContact.sectionTeam") }),
    ).toBeVisible({ timeout: 30_000 });
    await expect(
        inboxDialog.getByRole("group", { name: t("activeContact.sectionOrgContacts") }),
    ).toBeVisible({ timeout: 30_000 });
    await expect(
        inboxDialog.getByRole("group", { name: world.line.instance }),
    ).toBeVisible({ timeout: 30_000 });
    await expect(inboxDialog.getByRole("option", { name: /Channel Person/ })).toHaveCount(1);
    await expect(inboxDialog.getByRole("option", { name: /Only Channel/ })).toBeVisible({
        timeout: 30_000,
    });
    await expect(inboxDialog.getByRole("option", { name: /Bruno/ })).toBeVisible({
        timeout: 30_000,
    });
    const target = targetCombobox(inboxDialog);
    await target.fill("Bruno");
    await expect(inboxDialog.getByRole("option", { name: /Bruno/ })).toBeVisible({
        timeout: 15_000,
    });
    await expect(inboxDialog.getByRole("option", { name: /Channel Person/ })).toHaveCount(0);
    await target.fill(digits.slice(-4));
    await expect(inboxDialog.getByRole("option", { name: /Channel Person/ })).toBeVisible({
        timeout: 15_000,
    });
    await closeModal(session.page, inboxDialog);

    const internalDialog = await openFromInternal(session.page, harness.baseUrl, world.org.id);
    await expect(
        internalDialog.getByRole("combobox", { name: t("activeContact.fieldTarget") }),
    ).toBeVisible();
    await closeModal(session.page, internalDialog);

    const contactsDialog = await openFromContacts(session.page, harness.baseUrl, world.org.id);
    await expect(contactsDialog).toBeVisible();
    await closeModal(session.page, contactsDialog);

    expect(await listConversationsFor(tools, world.org, world.users.ana.token)).toHaveLength(
        conversationsBefore.length,
    );
    expect(await contactCount(tools, world.org)).toBe(contactsBefore);
});

test("[ACT-02] a new number is masked, checked only on open, created assigned to the opener, and the ninth digit reuses the same conversation", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act02");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const session = await openSession(loginAs, world, world.users.ana);
    const checks: string[] = [];
    session.page.on("request", (request) => {
        if (request.method() === "POST" && request.url().includes("/active-contact/check")) {
            checks.push(request.postData() ?? "");
        }
    });
    const dialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    const phone = await chooseNewNumber(dialog);
    const local = legacyNationalDigits(302);
    await phone.fill(local.slice(0, 6));
    await session.page.waitForTimeout(500);
    expect(checks).toHaveLength(0);
    await openButton(dialog).click();
    await expect(dialog.getByRole("alert")).toContainText(t("activeContact.errorIncomplete"));
    expect(checks).toHaveLength(0);
    await expect.poll(() => listConversationsFor(tools, world.org, world.users.ana.token)).toHaveLength(0);

    await phone.fill(local);
    await expect(phone).toHaveValue(/\(\d{2}\) \d{4,5}-\d{4}/);
    expect(checks).toHaveLength(0);
    await openButton(dialog).click();
    const conversationId = await expectConversationOpened(session.page, session.ui);
    const expectedPeer = `55${local.slice(0, 2)}9${local.slice(2)}`;
    const stored = await conversationAs(world, conversationId, world.users.ana.token);
    expect(stored.assignee_id).toBe(world.users.ana.actorId);
    expect(stored.external_peer).toBe(expectedPeer);
    const messages = await messagesAs(world, conversationId, world.users.ana.token);
    expect(messages).toHaveLength(0);
    await expectNoOutbound(sink, world.line.instance);
    const contactBody = await api.request<{ items: Array<{ phone?: string | null }> }>(
        "GET",
        `/admin/v1/orgs/${world.org.id}/contacts?limit=200`,
        world.org.token,
    );
    expect(contactBody.items.some((item) => (item.phone ?? "").replace(/\D/g, "") === expectedPeer)).toBe(
        true,
    );

    const reopenDialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    const withNinth = `${local.slice(0, 2)}9${local.slice(2)}`;
    await chooseNewNumber(reopenDialog);
    await fillPhone(reopenDialog, withNinth);
    await openButton(reopenDialog).click();
    const card = existingCard(reopenDialog);
    await expect(card).toBeVisible({ timeout: 30_000 });
    await expect(card).toContainText(t("activeContact.personalTag"));
    await expect(card.getByRole("button", { name: t("activeContact.open") })).toBeVisible();
    await card.getByRole("button", { name: t("activeContact.open") }).click();
    const reopenedId = await expectConversationOpened(session.page, session.ui);
    expect(reopenedId).toBe(conversationId);
    expect(
        await listConversationsFor(tools, world.org, world.users.ana.token),
    ).toHaveLength(1);
    await expectNoOutbound(sink, world.line.instance);
});

test("[ACT-03] invalid, unavailable and disconnected checks show their own message, never say invalid, and write nothing", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act03");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const session = await openSession(loginAs, world, world.users.ana);
    const unknownDigits = newPersonalDigits(310);
    await setUnknownNumbers(sink, world.line.instance, [`55${unknownDigits}`]);
    const contactsBefore = await contactCount(tools, world.org);

    const dialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, unknownDigits);
    await openButton(dialog).click();
    await expect(dialog.getByRole("alert")).toContainText(t("activeContact.errorNotOnWhatsApp"));
    expect(await dialog.textContent()).not.toMatch(/invalid/i);
    expect(await contactCount(tools, world.org)).toBe(contactsBefore);
    expect(await listConversationsFor(tools, world.org, world.users.ana.token)).toHaveLength(0);

    const unavailableDigits = newPersonalDigits(311);
    await failNumberCheck(sink, world.line.instance, { status: 500, times: 1 });
    await dialog.getByRole("button", { name: t("activeContact.targetNewNumber") }).click();
    await chooseNewNumber(dialog);
    const unavailableInput = await fillPhone(dialog, unavailableDigits);
    await openButton(dialog).click();
    await expect(dialog.getByText(t("activeContact.errorCheckUnavailable"))).toBeVisible({
        timeout: 30_000,
    });
    expect(await dialog.textContent()).not.toMatch(/invalid/i);
    await expect(unavailableInput).toHaveValue(/\(\d{2}\)/);
    expect(await contactCount(tools, world.org)).toBe(contactsBefore);
    await expectNoOutbound(sink, world.line.instance);
    await clearNumberCheckFailures(sink, world.line.instance);
    await dialog.getByRole("button", { name: t("activeContact.errorRetry") }).click();
    const openedId = await expectConversationOpened(session.page, session.ui);
    await expect(
        conversationAs(world, openedId, world.users.ana.token),
    ).resolves.toMatchObject({ assignee_id: world.users.ana.actorId });

    if (sink.connectionUpdate === undefined) {
        throw new Error("the evolution sink client has no connection update control");
    }
    await sink.connectionUpdate(world.line.instance, "close");
    await waitForIntegrationState(world, world.line.integration.id, (state) =>
        state.connection_state !== "connected",
    );
    const disconnectedDigits = newPersonalDigits(312);
    const reopenDialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(reopenDialog);
    await fillPhone(reopenDialog, disconnectedDigits);
    await openButton(reopenDialog).click();
    await expect(reopenDialog.getByText(t("activeContact.errorLineDisconnected"))).toBeVisible({
        timeout: 30_000,
    });
    expect(await reopenDialog.textContent()).not.toMatch(/invalid/i);
    expect(
        await conversationCountFor(tools, world.org, world.users.ana.token, `55${disconnectedDigits}`),
    ).toBe(0);
    await expectNoOutbound(sink, world.line.instance);
});

test("[ACT-04] reaching the check limit shows the rate limit message and writes nothing", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act04");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    for (let index = 0; index < 10; index += 1) {
        const digits = newPersonalDigits(320 + index);
        await api.request(
            "POST",
            `/admin/v1/orgs/${world.org.id}/active-contact/check`,
            world.users.ana.token,
            {
                target: { kind: "phone", phone: `+55${digits}` },
                integration_id: world.line.integration.id,
                destination: { kind: "personal" },
            },
        );
    }
    const session = await openSession(loginAs, world, world.users.ana);
    const contactsBefore = await contactCount(tools, world.org);
    const dialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    const digits = newPersonalDigits(330);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, digits);
    await openButton(dialog).click();
    await expect(dialog.getByText(t("activeContact.errorRateLimited"))).toBeVisible({
        timeout: 30_000,
    });
    expect(await dialog.textContent()).not.toMatch(/invalid/i);
    expect(await contactCount(tools, world.org)).toBe(contactsBefore);
    expect(
        await conversationCountFor(tools, world.org, world.users.ana.token, `55${digits}`),
    ).toBe(0);
    await expectNoOutbound(sink, world.line.instance);
});

function departmentName(department: JsonRecord): string {
    return String(department.name ?? "");
}

async function sendConversationMessage(page: Page, text: string): Promise<void> {
    await composerInput(page).fill(text);
    await composerSendButton(page).click();
    await expect(messageItem(page, text)).toBeVisible({ timeout: 30_000 });
}

async function waitOutboundText(
    sink: SinkClient,
    instance: string,
    text: string,
): Promise<{ key?: { id?: string }; text?: string }> {
    let found: { key?: { id?: string }; text?: string } | null = null;
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                found =
                    (records.find(
                        (record) => record.kind === "sendText" && (record.text ?? "").includes(text),
                    ) as { key?: { id?: string }; text?: string } | undefined) ?? null;
                return found !== null;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    if (found === null) {
        throw new Error("outbound message was not found");
    }
    return found;
}

async function waitConversationStatus(
    world: ActiveWorld,
    conversationId: string,
    token: string,
    predicate: (conversation: JsonRecord) => boolean,
    timeout = 30_000,
): Promise<JsonRecord> {
    let found: JsonRecord | null = null;
    await expect
        .poll(
            async () => {
                try {
                    const current = await conversationAs(world, conversationId, token);
                    found = predicate(current) ? current : null;
                    return found !== null;
                } catch {
                    return false;
                }
            },
            { timeout },
        )
        .toBe(true);
    if (found === null) {
        throw new Error("conversation did not reach the expected state");
    }
    return found;
}

test("[ACT-05] a disconnected line offers another line when one is available and opens the conversation on it", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act05");
    if (world.line === null || world.assistant === null) {
        throw new Error("the active contact line was not created");
    }
    const secondLine = await connectLine(world.stack, world.org, sink, {
        label: "act05-second",
        agentId: String(world.assistant.id),
    });
    const session = await openSession(loginAs, world, world.users.ana);
    const dialog = await openFromInbox(session.page, harness.baseUrl, world.org.id);
    const digits = newPersonalDigits(335);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, digits);
    await openButton(dialog).click();
    const lineSelect = dialog.getByRole("combobox", {
        name: t("activeContact.fieldLine"),
        exact: true,
    });
    await expect(lineSelect).toBeVisible({ timeout: 30_000 });
    const optionValues = await lineSelect
        .locator("option")
        .evaluateAll((options) => options.map((option) => (option as HTMLOptionElement).value));
    expect(optionValues).toContain(world.line.integration.id);
    expect(optionValues).toContain(secondLine.integration.id);

    if (sink.connectionUpdate === undefined) {
        throw new Error("the evolution sink client has no connection update control");
    }
    await sink.connectionUpdate(world.line.instance, "close");
    await waitForIntegrationState(world, world.line.integration.id, (state) =>
        state.connection_state !== "connected",
    );
    await lineSelect.selectOption(world.line.integration.id);
    await expect(dialog.getByText(t("activeContact.errorLineDisconnected"))).toBeVisible({
        timeout: 30_000,
    });
    await dialog.getByRole("button", { name: t("activeContact.chooseAnotherLine") }).click();
    await expect(dialog.getByText(t("activeContact.errorLineDisconnected"))).toBeHidden({
        timeout: 30_000,
    });
    await expect(lineSelect).toHaveValue(secondLine.integration.id);
    await openButton(dialog).click();
    const conversationId = await expectConversationOpened(session.page, session.ui);
    const stored = await conversationAs(world, conversationId, world.users.ana.token);
    expect(stored.integration_id).toBe(secondLine.integration.id);
    expect(stored.assignee_id).toBe(world.users.ana.actorId);
    await expectNoOutbound(sink, world.line.instance);
});

test("[ACT-06] department reopen, takeover, separation, move and a closed personal conversation follow the matrix", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act06");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const supportName = departmentName(world.support);
    const salesName = departmentName(world.sales);
    const digits = newPersonalDigits(340);
    const dialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, digits);
    await chooseDepartment(dialog, supportName);
    await expect(openButton(dialog)).toBeEnabled({ timeout: 30_000 });
    await expect(existingCard(dialog)).toHaveCount(0);
    await openButton(dialog).click();
    const companyId = await expectConversationOpened(ana.page, ana.ui);
    const created = await conversationAs(world, companyId, world.users.ana.token);
    expect(created.assignee_id).toBe(world.users.ana.actorId);
    expect(created.target_department_id).toBe(String(world.support.id));
    expect(created.personal).toBe(false);
    await expectNoOutbound(sink, world.line.instance);
    await sendConversationMessage(ana.page, "matrix history message");
    await waitOutboundText(sink, world.line.instance, "matrix history message");

    const brunoDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(brunoDialog);
    await fillPhone(brunoDialog, digits);
    await openButton(brunoDialog).click();
    const card = existingCard(brunoDialog);
    await expect(card).toBeVisible({ timeout: 30_000 });
    expect(await card.textContent()).toContain(supportName);
    expect(await card.textContent()).toContain(
        t("activeContact.takeoverHint").replace("{name}", "Ana").replace("{shortName}", "Ana"),
    );
    await expect(card.getByRole("button", { name: t("activeContact.takeover") })).toBeVisible();
    await card.getByRole("button", { name: t("activeContact.separate") }).click();
    const personalId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(personalId).not.toBe(companyId);
    const personal = await conversationAs(world, personalId, world.users.bruno.token);
    expect(personal.personal).toBe(true);
    expect(personal.assignee_id).toBe(world.users.bruno.actorId);
    expect(await messagesAs(world, personalId, world.users.bruno.token)).toHaveLength(0);
    const companyAfterSeparate = await conversationAs(world, companyId, world.users.ana.token);
    expect(companyAfterSeparate.assignee_id).toBe(world.users.ana.actorId);
    expect(companyAfterSeparate.target_department_id).toBe(String(world.support.id));
    const companyMessages = await messagesAs(world, companyId, world.users.ana.token);
    expect(companyMessages.some((message) => message.text === "matrix history message")).toBe(true);

    const moveDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(moveDialog);
    await fillPhone(moveDialog, digits);
    await openButton(moveDialog).click();
    await existingCard(moveDialog).getByRole("button", { name: t("activeContact.takeover") }).click();
    const movedId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(movedId).toBe(companyId);
    const taken = await conversationAs(world, companyId, world.users.bruno.token);
    expect(taken.assignee_id).toBe(world.users.bruno.actorId);
    expect(taken.target_department_id).toBe(String(world.support.id));
    const departmentSelect = bruno.ui.panelDepartmentSelect();
    await departmentSelect.focus();
    await expect
        .poll(
            async () =>
                await departmentSelect
                    .locator("option")
                    .evaluateAll(
                        (options, expected) =>
                            options.some(
                                (option) => (option as HTMLOptionElement).value === expected,
                            ),
                        String(world.sales.id),
                    ),
            { timeout: 30_000 },
        )
        .toBe(true);
    await departmentSelect.selectOption(String(world.sales.id));
    const moved = await waitConversationStatus(
        world,
        companyId,
        world.users.manager.token,
        (item) => item.target_department_id === String(world.sales.id),
    );
    expect(moved.assignee_id ?? null).toBeNull();
    await expect(messageItem(bruno.page, "matrix history message")).toBeVisible({ timeout: 30_000 });

    const pullDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(pullDialog);
    await fillPhone(pullDialog, digits);
    await openButton(pullDialog).click();
    const pullCard = existingCard(pullDialog);
    await expect(pullCard).toBeVisible({ timeout: 30_000 });
    expect(await pullCard.textContent()).toContain(salesName);
    await pullCard
        .getByRole("button", {
            name: t("activeContact.reopenAndTakeover").replace("{department}", salesName),
        })
        .click();
    const pulledId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(pulledId).toBe(companyId);
    const pulled = await conversationAs(world, companyId, world.users.bruno.token);
    expect(pulled.assignee_id).toBe(world.users.bruno.actorId);
    expect(pulled.target_department_id).toBe(String(world.sales.id));

    const backDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(backDialog);
    await fillPhone(backDialog, digits);
    await openButton(backDialog).click();
    const backCard = existingCard(backDialog);
    await expect(backCard).toBeVisible({ timeout: 30_000 });
    expect(await backCard.textContent()).toContain(salesName);
    expect(await backCard.textContent()).toContain(
        t("activeContact.takeoverHint").replace("{name}", "Bruno").replace("{shortName}", "Bruno"),
    );
    await backCard.getByRole("button", { name: t("activeContact.takeover") }).click();
    const backId = await expectConversationOpened(ana.page, ana.ui);
    expect(backId).toBe(companyId);
    const back = await conversationAs(world, companyId, world.users.ana.token);
    expect(back.assignee_id).toBe(world.users.ana.actorId);
    expect(back.target_department_id).toBe(String(world.sales.id));

    const closedDigits = newPersonalDigits(341);
    const personalDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(personalDialog);
    await fillPhone(personalDialog, closedDigits);
    await openButton(personalDialog).click();
    const closedPersonalId = await expectConversationOpened(ana.page, ana.ui);
    await sendConversationMessage(ana.page, "personal to close");
    await headerMoreButton(ana.page).click();
    await ana.page.getByRole("menuitem", { name: t("conversation.close") }).click();
    const closeDialog = ana.page.getByRole("dialog", {
        name: t("conversation.closeConfirmTitle"),
    });
    await expect(closeDialog).toBeVisible({ timeout: 15_000 });
    await closeDialog.getByRole("button", { name: t("conversation.close"), exact: true }).click();
    await waitConversationStatus(world, closedPersonalId, world.users.ana.token, (item) =>
        item.status === "closed",
    );
    const reopenDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(reopenDialog);
    await fillPhone(reopenDialog, closedDigits);
    await openButton(reopenDialog).click();
    const reopenCard = existingCard(reopenDialog);
    await expect(reopenCard).toBeVisible({ timeout: 30_000 });
    await expect(reopenCard).toContainText(t("activeContact.personalTag"));
    await expect(reopenCard).toContainText(t("activeContact.statusClosed"));
    await reopenCard.getByRole("button", { name: t("activeContact.open") }).click();
    const reopenedPersonalId = await expectConversationOpened(ana.page, ana.ui);
    expect(reopenedPersonalId).toBe(closedPersonalId);
    await waitConversationStatus(world, closedPersonalId, world.users.ana.token, (item) =>
        item.status !== "closed",
    );
});

test("[ACT-07] personal rows of the matrix stay isolated and a company conversation reopens by default", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act07");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const supportName = departmentName(world.support);
    const digits = newPersonalDigits(350);

    const anaDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(anaDialog);
    await fillPhone(anaDialog, digits);
    await openButton(anaDialog).click();
    const anaPersonalId = await expectConversationOpened(ana.page, ana.ui);
    await sendConversationMessage(ana.page, "ana personal secret");
    await waitOutboundText(sink, world.line.instance, "ana personal secret");

    const brunoDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(brunoDialog);
    await fillPhone(brunoDialog, digits);
    const checkResponse = bruno.page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().endsWith("/active-contact/check"),
    );
    await openButton(brunoDialog).click();
    const response = await checkResponse;
    expect(response.status()).toBe(200);
    const checkBody = (await response.json()) as Record<string, unknown>;
    expect(checkBody.existing).toBeNull();
    expect(checkBody.suggested).toBe("create");
    const brunoPersonalId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(brunoPersonalId).not.toBe(anaPersonalId);
    expect((await conversationAs(world, brunoPersonalId, world.users.bruno.token)).personal).toBe(
        true,
    );
    expect(await messagesAs(world, brunoPersonalId, world.users.bruno.token)).toHaveLength(0);
    expect((await messagesAs(world, anaPersonalId, world.users.ana.token)).length).toBeGreaterThan(
        0,
    );

    const row2Digits = newPersonalDigits(351);
    const row2Dialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(row2Dialog);
    await fillPhone(row2Dialog, row2Digits);
    await openButton(row2Dialog).click();
    const row2PersonalId = await expectConversationOpened(ana.page, ana.ui);
    await sendConversationMessage(ana.page, "row two personal stays alone");
    await waitOutboundText(sink, world.line.instance, "row two personal stays alone");

    const departmentDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(departmentDialog);
    await fillPhone(departmentDialog, row2Digits);
    await chooseDepartment(departmentDialog, supportName);
    await expect(openButton(departmentDialog)).toBeEnabled({ timeout: 30_000 });
    await expect(existingCard(departmentDialog)).toHaveCount(0);
    await openButton(departmentDialog).click();
    const row2CompanyId = await expectConversationOpened(ana.page, ana.ui);
    expect(row2CompanyId).not.toBe(row2PersonalId);
    const row2Company = await conversationAs(world, row2CompanyId, world.users.ana.token);
    expect(row2Company.personal).toBe(false);
    expect(row2Company.target_department_id).toBe(String(world.support.id));
    expect(await messagesAs(world, row2CompanyId, world.users.ana.token)).toHaveLength(0);
    expect((await messagesAs(world, row2PersonalId, world.users.ana.token)).length).toBeGreaterThan(
        0,
    );

    const row3Digits = newPersonalDigits(352);
    const row3AnaDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(row3AnaDialog);
    await fillPhone(row3AnaDialog, row3Digits);
    await openButton(row3AnaDialog).click();
    const row3AnaPersonalId = await expectConversationOpened(ana.page, ana.ui);
    const row3BrunoDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(row3BrunoDialog);
    await fillPhone(row3BrunoDialog, row3Digits);
    await chooseDepartment(row3BrunoDialog, departmentName(world.sales));
    await expect(openButton(row3BrunoDialog)).toBeEnabled({ timeout: 30_000 });
    await expect(existingCard(row3BrunoDialog)).toHaveCount(0);
    await openButton(row3BrunoDialog).click();
    const row3CompanyId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(row3CompanyId).not.toBe(row3AnaPersonalId);
    const row3Company = await conversationAs(world, row3CompanyId, world.users.bruno.token);
    expect(row3Company.personal).toBe(false);
    expect(row3Company.target_department_id).toBe(String(world.sales.id));
    expect(await messagesAs(world, row3CompanyId, world.users.bruno.token)).toHaveLength(0);

    const reopenDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(reopenDialog);
    await fillPhone(reopenDialog, row3Digits);
    await openButton(reopenDialog).click();
    const reopenCard = existingCard(reopenDialog);
    await expect(reopenCard).toBeVisible({ timeout: 30_000 });
    expect(await reopenCard.textContent()).toContain(departmentName(world.sales));
    expect(await reopenCard.textContent()).toContain(
        t("activeContact.takeoverHint").replace("{name}", "Bruno").replace("{shortName}", "Bruno"),
    );
    await reopenCard.getByRole("button", { name: t("activeContact.takeover") }).click();
    const reopenedCompanyId = await expectConversationOpened(ana.page, ana.ui);
    expect(reopenedCompanyId).toBe(row3CompanyId);
    const reopenedCompany = await conversationAs(world, row3CompanyId, world.users.ana.token);
    expect(reopenedCompany.assignee_id).toBe(world.users.ana.actorId);
    expect(reopenedCompany.target_department_id).toBe(String(world.sales.id));
    expect((await conversationAs(world, row3AnaPersonalId, world.users.ana.token)).personal).toBe(
        true,
    );
});

test("[ACT-08] a stale version answers 409 and two simultaneous creations produce one conversation", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act08");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const supportName = departmentName(world.support);
    const digits = newPersonalDigits(360);
    const createDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(createDialog);
    await fillPhone(createDialog, digits);
    await chooseDepartment(createDialog, supportName);
    await expect(openButton(createDialog)).toBeEnabled({ timeout: 30_000 });
    await openButton(createDialog).click();
    const conversationId = await expectConversationOpened(ana.page, ana.ui);
    const before = await conversationAs(world, conversationId, world.users.ana.token);
    const versionBefore = Number(before.version ?? 0);

    const staleDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(staleDialog);
    await fillPhone(staleDialog, digits);
    await openButton(staleDialog).click();
    const staleCard = existingCard(staleDialog);
    await expect(staleCard).toBeVisible({ timeout: 30_000 });
    await expect(staleCard.getByRole("button", { name: t("activeContact.takeover") })).toBeVisible();

    const transfer = await httpCall(
        harness.baseUrl,
        "POST",
        `/admin/v1/orgs/${world.org.id}/conversations/${conversationId}/transfer`,
        world.users.manager.token,
        { department_id: String(world.sales.id), reason: "move while modal is open" },
    );
    expect(transfer.status).toBe(200);
    const afterTransfer = await conversationAs(world, conversationId, world.users.manager.token);
    const versionAfterTransfer = Number(afterTransfer.version ?? 0);
    expect(versionAfterTransfer).toBeGreaterThan(versionBefore);
    expect(afterTransfer.assignee_id ?? null).toBeNull();

    await staleCard.getByRole("button", { name: t("activeContact.takeover") }).click();
    await expect(staleDialog.getByText(t("activeContact.existingChangedTitle"))).toBeVisible({
        timeout: 30_000,
    });
    await expect(staleDialog.getByText(t("activeContact.existingChangedBody"))).toBeVisible();
    await expect(existingCard(staleDialog)).toBeVisible();
    const afterConflict = await conversationAs(world, conversationId, world.users.manager.token);
    expect(afterConflict.assignee_id ?? null).toBeNull();
    expect(Number(afterConflict.version ?? 0)).toBe(versionAfterTransfer);
    await existingCard(staleDialog)
        .getByRole("button", {
            name: t("activeContact.reopenAndTakeover").replace(
                "{department}",
                departmentName(world.sales),
            ),
        })
        .click();
    const confirmedId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(confirmedId).toBe(conversationId);
    const afterConfirm = await conversationAs(world, conversationId, world.users.manager.token);
    expect(afterConfirm.assignee_id).toBe(world.users.bruno.actorId);
    expect(afterConfirm.target_department_id).toBe(String(world.sales.id));

    const raceDigits = newPersonalDigits(361);
    const anaRace = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    const brunoRace = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(anaRace);
    await fillPhone(anaRace, raceDigits);
    await chooseDepartment(anaRace, supportName);
    await chooseNewNumber(brunoRace);
    await fillPhone(brunoRace, raceDigits);
    await chooseDepartment(brunoRace, supportName);
    await expect(openButton(anaRace)).toBeEnabled({ timeout: 30_000 });
    await expect(openButton(brunoRace)).toBeEnabled({ timeout: 30_000 });
    await Promise.all([openButton(anaRace).click(), openButton(brunoRace).click()]);
    await expect
        .poll(
            () => [conversationIdFromUrl(ana.page), conversationIdFromUrl(bruno.page)].filter(Boolean).length,
            { timeout: 30_000 },
        )
        .toBeGreaterThan(0);
    const anaId = conversationIdFromUrl(ana.page);
    const first = anaId !== "" ? ana : bruno;
    const second = anaId !== "" ? bruno : ana;
    const secondDialog = modal(second.page);
    await expect(secondDialog).toBeVisible({ timeout: 15_000 });
    await expect(secondDialog.getByText(t("activeContact.existingChangedTitle"))).toBeVisible({
        timeout: 30_000,
    });
    await expect(existingCard(secondDialog)).toBeVisible();
    await existingCard(secondDialog)
        .getByRole("button", { name: t("activeContact.takeover") })
        .click();
    const resolvedId = await expectConversationOpened(second.page, second.ui);
    expect(resolvedId).toBe(conversationIdFromUrl(first.page));
    expect(
        await conversationCountFor(tools, world.org, world.users.manager.token, `55${raceDigits}`),
    ).toBe(1);
    const resolved = await conversationAs(
        world,
        resolvedId,
        second === ana ? world.users.ana.token : world.users.bruno.token,
    );
    expect(resolved.assignee_id).toBe(second === ana ? world.users.ana.actorId : world.users.bruno.actorId);
});

const PRIVATE_PNG = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    "base64",
);

function normalizedBody(text: string, ids: string[]): string {
    let result = text;
    for (const id of ids) {
        result = result.split(id).join("<id>");
    }
    return result;
}

async function waitOrgContactNamed(
    tools: Tools,
    org: E2eOrg,
    token: string,
    digits: string,
    name: string,
    timeout = 60_000,
): Promise<{ id: string; name: string; phone?: string | null }> {
    let found: { id: string; name: string; phone?: string | null } | null = null;
    await expect
        .poll(
            async () => {
                try {
                    const page = await tools.api.request<{
                        items: Array<{ id: string; name: string; phone?: string | null }>;
                    }>("GET", `/admin/v1/orgs/${org.id}/contacts?limit=200`, token);
                    found =
                        page.items.find(
                            (item) => (item.phone ?? "").replace(/\D/g, "") === digits,
                        ) ?? null;
                    return found !== null && found.name === name;
                } catch {
                    return false;
                }
            },
            { timeout },
        )
        .toBe(true);
    if (found === null) {
        throw new Error("contact was not found");
    }
    return found;
}

async function expectDeniedPage(page: Page, baseUrl: string, orgId: string, conversationId: string, secret: string): Promise<void> {
    await page.goto(
        `${baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/internal/line/${encodeURIComponent(conversationId)}`,
    );
    await expect(page.getByText(t("inbox.deniedTitle"))).toBeVisible({ timeout: 30_000 });
    const content = await page.content();
    expect(content).not.toContain(secret);
}

test("[ACT-09] Ana's personal conversation is invisible to Bruno, the manager, the org token and Carla across screens, API, events and media", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
    pushSink,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act09");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const line = world.line;
    const other = await createOtherOrg(tools, "act09b");
    const digits = newPersonalDigits(370);
    const peer = `55${digits}`;
    const jid = fictionalJid(peer);
    await setSinkContacts(sink, line.instance, [{ remoteJid: jid, pushName: "Isolated Client" }]);
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const manager = await openSession(loginAs, world, world.users.manager);
    const carla = await openSession(loginAs, other, other.user);
    const secret = `ANA-PRIVATE-${randomUUID().slice(0, 8)}`;
    const dialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, digits);
    await openButton(dialog).click();
    const personalId = await expectConversationOpened(ana.page, ana.ui);
    await sendConversationMessage(ana.page, secret);
    await waitOutboundText(sink, line.instance, secret);

    const fileName = `private-${randomUUID().slice(0, 6)}.png`;
    await composerInput(ana.page).fill("private photo");
    await ana.page.locator('input[type="file"]').setInputFiles({
        name: fileName,
        mimeType: "image/png",
        buffer: PRIVATE_PNG,
    });
    await expect(
        conversationRegion(ana.page)
            .getByRole("group", { name: t("conversation.files.queueLabel") })
            .getByText(fileName),
    ).toBeVisible({ timeout: 15_000 });
    await composerSendButton(ana.page).click();
    await expect(messageItem(ana.page, "private photo")).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(line.instance);
                return records.some(
                    (record) => record.kind === "sendMedia" && record.fileName === fileName,
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await waitOrgContactNamed(tools, world.org, world.users.manager.token, peer, "Isolated Client");

    let attachmentUrl = "";
    await expect
        .poll(
            async () => {
                const messages = await messagesAs(world, personalId, world.users.ana.token);
                const withAttachment = messages.find(
                    (message) =>
                        Array.isArray(message.attachments) &&
                        (message.attachments as Array<{ url?: string | null }>).some(
                            (item) => typeof item.url === "string" && item.url.startsWith("/admin/"),
                        ),
                );
                const attachments = withAttachment?.attachments as
                    | Array<{ url?: string | null }>
                    | undefined;
                attachmentUrl = attachments?.find((item) => typeof item.url === "string")?.url ?? "";
                return attachmentUrl;
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const ownerMedia = await fetch(`${harness.baseUrl}${attachmentUrl}`, {
        headers: { authorization: `Bearer ${world.users.ana.token}` },
    });
    expect(ownerMedia.status).toBe(200);
    expect(ownerMedia.headers.get("content-type") ?? "").toContain("image/png");
    const ownerBytes = Buffer.from(await ownerMedia.arrayBuffer());
    expect(ownerBytes.subarray(0, 4).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47]))).toBe(true);

    const anaConversation = await conversationAs(world, personalId, world.users.ana.token);
    const version = String(anaConversation.version ?? 1);
    const avatarVersion =
        typeof anaConversation.avatar_version === "string" ? anaConversation.avatar_version : "1";
    const avatarUrl = `/admin/v1/orgs/${world.org.id}/conversations/${personalId}/avatar?kind=contact&v=${encodeURIComponent(avatarVersion)}`;
    const missingId = uuidV7();
    const hiddenActors: Array<{
        label: string;
        token: string;
        org: E2eOrg;
        origin: "org" | "other";
    }> = [
        { label: "bruno", token: world.users.bruno.token, org: world.org, origin: "org" },
        { label: "manager", token: world.users.manager.token, org: world.org, origin: "org" },
        { label: "token", token: world.orgToken, org: world.org, origin: "org" },
        { label: "carla", token: other.user.token, org: other.org, origin: "other" },
    ];
    for (const actor of hiddenActors) {
        const detailHidden = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/conversations/${personalId}`,
            actor.token,
        );
        const detailMissing = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/conversations/${missingId}`,
            actor.token,
        );
        expect(detailHidden.status, actor.label).toBe(404);
        expect(detailMissing.status, actor.label).toBe(404);
        expect(normalizedBody(detailHidden.text, [personalId, missingId]), actor.label).toBe(
            normalizedBody(detailMissing.text, [personalId, missingId]),
        );
        const messagesHidden = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/conversations/${personalId}/messages`,
            actor.token,
        );
        const messagesMissing = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/conversations/${missingId}/messages`,
            actor.token,
        );
        expect(messagesHidden.status, actor.label).toBe(404);
        expect(normalizedBody(messagesHidden.text, [personalId, missingId]), actor.label).toBe(
            normalizedBody(messagesMissing.text, [personalId, missingId]),
        );
        const actions: Array<{
            action: string;
            body?: unknown;
            headers?: Record<string, string>;
        }> = [
            {
                action: "transfer",
                body: { department_id: String(world.support.id), reason: "try" },
            },
            { action: "assign", body: { actor_id: world.users.ana.actorId } },
            { action: "takeover" },
            { action: "handback" },
            { action: "close", headers: { "if-match": version } },
            { action: "reopen", headers: { "if-match": version } },
        ];
        for (const action of actions) {
            const hidden = await httpCall(
                harness.baseUrl,
                "POST",
                `/admin/v1/orgs/${actor.org.id}/conversations/${personalId}/${action.action}`,
                actor.token,
                action.body,
                action.headers ?? {},
            );
            const missing = await httpCall(
                harness.baseUrl,
                "POST",
                `/admin/v1/orgs/${actor.org.id}/conversations/${missingId}/${action.action}`,
                actor.token,
                action.body,
                action.headers ?? {},
            );
            expect(hidden.status, `${actor.label} ${action.action}`).toBe(404);
            expect(missing.status, `${actor.label} ${action.action}`).toBe(404);
            expect(
                normalizedBody(hidden.text, [personalId, missingId]),
                `${actor.label} ${action.action}`,
            ).toBe(normalizedBody(missing.text, [personalId, missingId]));
        }
        const media = await httpCall(
            harness.baseUrl,
            "GET",
            attachmentUrl,
            actor.token,
        );
        if (actor.origin === "org") {
            expect(media.status, `${actor.label} media`).toBe(404);
            expect(media.text).not.toContain("PNG");
            const avatar = await httpCall(harness.baseUrl, "GET", avatarUrl, actor.token);
            expect(avatar.status, `${actor.label} avatar`).toBe(404);
        } else {
            expect(media.status, `${actor.label} media`).toBe(403);
            const otherUrl = attachmentUrl.replace(
                `/admin/v1/orgs/${world.org.id}/`,
                `/admin/v1/orgs/${other.org.id}/`,
            );
            const otherMedia = await httpCall(harness.baseUrl, "GET", otherUrl, actor.token);
            expect(otherMedia.status, `${actor.label} media`).toBe(404);
            const originalAvatar = await httpCall(harness.baseUrl, "GET", avatarUrl, actor.token);
            expect(originalAvatar.status, `${actor.label} avatar`).toBe(403);
            const otherAvatarUrl = avatarUrl.replace(
                `/admin/v1/orgs/${world.org.id}/`,
                `/admin/v1/orgs/${other.org.id}/`,
            );
            const otherAvatar = await httpCall(
                harness.baseUrl,
                "GET",
                otherAvatarUrl,
                actor.token,
            );
            expect(otherAvatar.status, `${actor.label} avatar`).toBe(404);
        }
        for (const query of [
            `q=${encodeURIComponent(secret)}`,
            `q=${encodeURIComponent("Isolated Client")}`,
            `q=${encodeURIComponent(peer)}`,
            "line=personal&line_owner=me",
        ]) {
            const list = await httpCall(
                harness.baseUrl,
                "GET",
                `/admin/v1/orgs/${actor.org.id}/conversations?${query}`,
                actor.token,
            );
            expect(list.status, `${actor.label} list`).toBe(200);
            expect(list.text, `${actor.label} list`).not.toContain(secret);
            expect(list.text, `${actor.label} list`).not.toContain(personalId);
            const items = Array.isArray(list.json?.items) ? list.json?.items : [];
            expect(
                (items as Array<{ id?: string }>).every((item) => item.id !== personalId),
                `${actor.label} ${query}`,
            ).toBe(true);
        }
        const all = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/conversations?limit=200`,
            actor.token,
        );
        expect(all.status, `${actor.label} all`).toBe(200);
        expect(all.text, `${actor.label} all`).not.toContain(secret);
        expect(all.text, `${actor.label} all`).not.toContain(personalId);
        const allItems = Array.isArray(all.json?.items) ? all.json?.items : [];
        const counts = all.json?.counts as Record<string, unknown> | undefined;
        expect(counts?.all ?? allItems.length, `${actor.label} counts`).toBe(
            (allItems as unknown[]).length,
        );
        const targets = await httpCall(
            harness.baseUrl,
            "GET",
            `/admin/v1/orgs/${actor.org.id}/active-contact/targets?q=${encodeURIComponent("Isolated Client")}`,
            actor.token,
        );
        if (actor.label === "token") {
            expect(targets.status, `${actor.label} targets`).toBe(403);
        } else {
            expect(targets.status, `${actor.label} targets`).toBe(200);
        }
        expect(targets.text, `${actor.label} targets`).not.toContain(secret);
        expect(targets.text, `${actor.label} targets`).not.toContain(personalId);
    }
    const backup = await httpCall(
        harness.baseUrl,
        "GET",
        `/admin/v1/orgs/${world.org.id}/backup?with_conversations=true`,
        world.orgToken,
    );
    expect(backup.status).toBe(200);
    expect(backup.text).not.toContain(secret);
    expect(backup.text).not.toContain(personalId);
    expect(Number(backup.json?.personal_conversations_omitted ?? 0)).toBeGreaterThanOrEqual(1);

    const unchanged = await conversationAs(world, personalId, world.users.ana.token);
    expect(Number(unchanged.version ?? 0)).toBe(Number(version));
    expect(unchanged.assignee_id).toBe(world.users.ana.actorId);
    expect((await messagesAs(world, personalId, world.users.ana.token)).some((item) => item.text === secret)).toBe(
        true,
    );

    await expectDeniedPage(bruno.page, harness.baseUrl, world.org.id, personalId, secret);
    await expectDeniedPage(manager.page, harness.baseUrl, world.org.id, personalId, secret);
    await expectDeniedPage(carla.page, harness.baseUrl, other.org.id, personalId, secret);

    for (const session of [bruno, manager]) {
        await session.page.goto(`${harness.baseUrl}/orgs/${world.org.id}/inbox`);
        await expect(
            session.page.getByRole("complementary", { name: t("inbox.workspaceListRegion") }),
        ).toBeVisible({ timeout: 30_000 });
        const inboxBefore = await session.page.content();
        expect(inboxBefore).not.toContain(secret);
        expect(inboxBefore).not.toContain(personalId);
        const search = session.page.getByLabel(t("inbox.searchLabel"));
        await search.fill(secret);
        await session.page.waitForTimeout(600);
        const inboxContent = await session.page.content();
        expect(inboxContent).not.toContain(personalId);
        await expect(
            session.page.locator("li.poph-conv-item").filter({ hasText: secret }),
        ).toHaveCount(0);
        const customerLink = session.page
            .getByRole("link", { name: /^Customer service/ })
            .first();
        expect(await customerLink.locator(".poph-navrail__count").count()).toBe(0);
        const internalLink = session.page
            .getByRole("link", { name: /^Internal chats/ })
            .first();
        expect(await internalLink.locator(".poph-navrail__count").count()).toBe(0);

        await session.page.goto(`${harness.baseUrl}/orgs/${world.org.id}/inbox/internal`);
        await expect(session.page.getByLabel(t("internal.searchLabel"))).toBeVisible({
            timeout: 30_000,
        });
        await expect(session.page.locator(`li[data-conversation-id="${personalId}"]`)).toHaveCount(
            0,
        );
        expect(await session.page.content()).not.toContain(secret);

        const contacts = new ContactsScreenPage(session.page, harness.baseUrl);
        await contacts.goto(world.org.id);
        await contacts.searchBox().fill("Isolated Client");
        const contactRow = contacts.rowButton("Isolated Client");
        const noMatch = session.page.getByText("No matching contacts");
        await expect(contactRow.or(noMatch).first()).toBeVisible({ timeout: 30_000 });
        if ((await contactRow.count()) > 0) {
            await contacts.openRow("Isolated Client");
            await contacts.expectDetails("Isolated Client");
            await expect(session.page.getByText(t("contacts.noConversations"))).toBeVisible({
                timeout: 15_000,
            });
            const detailsContent = await session.page.content();
            expect(detailsContent).not.toContain(secret);
            expect(detailsContent).not.toContain(personalId);
        } else {
            expect(await session.page.content()).not.toContain(secret);
            expect(await session.page.content()).not.toContain(personalId);
        }
    }

    const brunoRecorder = await startSseRecorder({
        baseUrl: harness.baseUrl,
        orgId: world.org.id,
        token: world.users.bruno.token,
    });
    const managerRecorder = await startSseRecorder({
        baseUrl: harness.baseUrl,
        orgId: world.org.id,
        token: world.users.manager.token,
    });
    await brunoRecorder.start();
    await managerRecorder.start();
    const endpoint = await pushSinkEndpoint(pushSink, "act09-manager");
    await pushSink.reset(endpoint);
    await registerPushSubscriptionViaApi(world.stack, world.org, world.users.manager.token, endpoint);
    const liveSecret = `ANA-PRIVATE-LIVE-${randomUUID().slice(0, 8)}`;
    await sendConversationMessage(ana.page, liveSecret);
    await waitOutboundText(sink, line.instance, liveSecret);
    await ana.page.waitForTimeout(1200);
    for (const recorder of [brunoRecorder, managerRecorder]) {
        const leak = recorder.events.some(
            (event) =>
                event.conversation_id === personalId ||
                JSON.stringify(event).includes(personalId) ||
                JSON.stringify(event).includes(secret) ||
                JSON.stringify(event).includes(liveSecret),
        );
        expect(leak).toBe(false);
    }
    expect(await pushSink.count(endpoint)).toBe(0);
    await brunoRecorder.stop();
    await managerRecorder.stop();
    const replay = await startSseRecorder({
        baseUrl: harness.baseUrl,
        orgId: world.org.id,
        token: world.users.bruno.token,
    });
    await replay.start({ lastEventId: 0 });
    await bruno.page.waitForTimeout(700);
    expect(
        replay.events.some(
            (event) =>
                event.conversation_id === personalId ||
                JSON.stringify(event).includes(secret) ||
                JSON.stringify(event).includes(liveSecret),
        ),
    ).toBe(false);
    await replay.stop();
    expect((await ana.page.content()).includes(liveSecret)).toBe(true);
});

test("[ACT-10] the department assistant answers only after the first human message and profile names appear without replacing a saved name", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
    llm,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act10");
    if (world.line === null || world.assistant === null) {
        throw new Error("the active contact line was not created");
    }
    const line = world.line;
    const ana = await openSession(loginAs, world, world.users.ana);
    const supportName = departmentName(world.support);
    const digits = newPersonalDigits(380);
    const peer = `55${digits}`;
    const jid = fictionalJid(peer);
    const dialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(dialog);
    await fillPhone(dialog, digits);
    await chooseDepartment(dialog, supportName);
    const assistantSwitch = dialog.getByRole("switch", {
        name: new RegExp(escapeRegExp(world.assistantName)),
    });
    await expect(assistantSwitch).toBeVisible({ timeout: 30_000 });
    await expect(assistantSwitch).not.toBeChecked();
    await assistantSwitch.click();
    await expect(assistantSwitch).toBeChecked();
    await expect(openButton(dialog)).toBeEnabled({ timeout: 30_000 });
    await openButton(dialog).click();
    const conversationId = await expectConversationOpened(ana.page, ana.ui);
    const opened = await conversationAs(world, conversationId, world.users.ana.token);
    expect(opened.assistant_after_first_message ?? null).toBeNull();
    expect(opened.assignee_id).toBe(world.users.ana.actorId);
    expect(opened.agent_id).toBe(String(world.assistant.id));
    expect(opened.target_department_id).toBe(String(world.support.id));
    await expectNoOutbound(sink, line.instance);
    await llm.reset();

    await sink.inbound.text(line.instance, {
        id: `act10-early-${randomUUID()}`,
        jid,
        pushName: "Assistant Client",
        text: "customer writes before the human",
    });
    await ana.page.waitForTimeout(1200);
    expect((await llm.requests()).filter((request) => JSON.stringify(request.messages).includes("customer writes before the human"))).toHaveLength(0);
    await expectNoOutbound(sink, line.instance);

    await sendConversationMessage(ana.page, "first human message");
    await waitOutboundText(sink, line.instance, "first human message");
    const handed = await waitConversationStatus(
        world,
        conversationId,
        world.users.ana.token,
        (item) => item.status === "open" && (item.assignee_id ?? null) === null,
    );
    expect(handed.agent_id).toBe(String(world.assistant.id));
    await sink.inbound.text(line.instance, {
        id: `act10-question-${randomUUID()}`,
        jid,
        pushName: "Assistant Client",
        text: "question for the assistant",
    });
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(line.instance);
                return records.some(
                    (record) =>
                        record.kind === "sendText" &&
                        (record.text ?? "").startsWith("Stub reply"),
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    const requests = await llm.requests();
    expect(
        requests.some((request) => JSON.stringify(request.messages).includes("question for the assistant")),
    ).toBe(true);
    await expect(
        conversationRegion(ana.page).locator("li.poph-conv-msg--agent").first(),
    ).toBeVisible({ timeout: 30_000 });

    const profileDigits = newPersonalDigits(381);
    const profilePeer = `55${profileDigits}`;
    const profileJid = fictionalJid(profilePeer);
    await setSinkContacts(sink, line.instance, [
        { remoteJid: profileJid, pushName: "Profile Client" },
    ]);
    const profileDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(profileDialog);
    await fillPhone(profileDialog, profileDigits);
    await openButton(profileDialog).click();
    const profileConversationId = await expectConversationOpened(ana.page, ana.ui);
    await waitOrgContactNamed(tools, world.org, world.users.manager.token, profilePeer, "Profile Client");
    const contacts = new ContactsScreenPage(ana.page, harness.baseUrl);
    await contacts.goto(world.org.id);
    await contacts.searchBox().fill("Profile Client");
    await expect(contacts.rowButton("Profile Client")).toBeVisible({ timeout: 30_000 });
    await ana.page.goto(
        `${harness.baseUrl}/orgs/${world.org.id}/inbox/internal/line/${profileConversationId}`,
    );
    await expect(composerInput(ana.page)).toBeVisible({ timeout: 30_000 });
    await sendConversationMessage(ana.page, "hello profile client");
    await waitOutboundText(sink, line.instance, "hello profile client");
    await sink.inbound.text(line.instance, {
        id: `act10-profile-${randomUUID()}`,
        jid: profileJid,
        pushName: "Push Client",
        text: "customer replies with a name",
    });
    await expect(
        conversationRegion(ana.page).getByRole("heading", { level: 1, name: "Push Client" }),
    ).toBeVisible({ timeout: 30_000 });
    expect(await conversationAs(world, profileConversationId, world.users.ana.token)).toBeDefined();

    const savedDigits = newPersonalDigits(382);
    const savedPeer = `55${savedDigits}`;
    const savedJid = fictionalJid(savedPeer);
    await setSinkContacts(sink, line.instance, [
        { remoteJid: savedJid, pushName: "Profile Other" },
    ]);
    if (sink.contactsUpsert === undefined) {
        throw new Error("the evolution sink client has no contacts upsert control");
    }
    await sink.contactsUpsert(line.instance, [
        { remoteJid: savedJid, name: "Saved Client" },
    ]);
    await ana.page.waitForTimeout(500);
    const savedDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(savedDialog);
    await fillPhone(savedDialog, savedDigits);
    await openButton(savedDialog).click();
    await expectConversationOpened(ana.page, ana.ui);
    await ana.page.waitForTimeout(1200);
    await waitOrgContactNamed(tools, world.org, world.users.manager.token, savedPeer, "Saved Client");
});

test("[ACT-11] customer replies route by quote then by the last conversation that wrote, never to a personal conversation without outbound", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act11");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const digits = newPersonalDigits(390);
    const peer = `55${digits}`;
    const jid = fictionalJid(peer);

    const anaDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(anaDialog);
    await fillPhone(anaDialog, digits);
    await openButton(anaDialog).click();
    const anaPersonalId = await expectConversationOpened(ana.page, ana.ui);
    await sendConversationMessage(ana.page, "ana first outbound");
    const anaOutbound = await waitOutboundText(sink, world.line.instance, "ana first outbound");
    const anaExternalId = anaOutbound.key?.id ?? "";
    expect(anaExternalId).not.toBe("");

    const brunoDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(brunoDialog);
    await fillPhone(brunoDialog, digits);
    await openButton(brunoDialog).click();
    const brunoPersonalId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(brunoPersonalId).not.toBe(anaPersonalId);
    await sendConversationMessage(bruno.page, "bruno last outbound");
    await waitOutboundText(sink, world.line.instance, "bruno last outbound");

    await sink.inbound.text(world.line.instance, {
        id: `act11-plain-${randomUUID()}`,
        jid,
        pushName: "Routing Client",
        text: "customer plain reply",
    });
    await expect
        .poll(
            async () =>
                (await messagesAs(world, brunoPersonalId, world.users.bruno.token)).some(
                    (message) => message.text === "customer plain reply",
                ),
            { timeout: 30_000 },
        )
        .toBe(true);
    expect(
        (await messagesAs(world, anaPersonalId, world.users.ana.token)).some(
            (message) => message.text === "customer plain reply",
        ),
    ).toBe(false);
    await expect(messageItem(bruno.page, "customer plain reply")).toBeVisible({ timeout: 30_000 });
    await expect(messageItem(ana.page, "customer plain reply")).toHaveCount(0);

    await sink.inbound.text(world.line.instance, {
        id: `act11-quote-${randomUUID()}`,
        jid,
        pushName: "Routing Client",
        text: "customer quote reply",
        reply: {
            stanzaId: anaExternalId,
            remoteJid: jid,
            quotedMessage: { conversation: "ana first outbound" },
        },
    });
    await expect
        .poll(
            async () =>
                (await messagesAs(world, anaPersonalId, world.users.ana.token)).some(
                    (message) => message.text === "customer quote reply",
                ),
            { timeout: 30_000 },
        )
        .toBe(true);
    const brunoMessages = await messagesAs(world, brunoPersonalId, world.users.bruno.token);
    expect(brunoMessages.some((message) => message.text === "customer quote reply")).toBe(false);
    expect(JSON.stringify(brunoMessages)).not.toContain("ana first outbound");
    expect(JSON.stringify(brunoMessages)).not.toContain("customer quote reply");
    await expect(messageItem(ana.page, "customer quote reply")).toBeVisible({ timeout: 30_000 });
    await expect(messageItem(bruno.page, "customer quote reply")).toHaveCount(0);
    expect(await bruno.page.content()).not.toContain("ana first outbound");

    const digits3 = newPersonalDigits(391);
    const peer3 = `55${digits3}`;
    const jid3 = fictionalJid(peer3);
    const anaThirdDialog = await openFromInbox(ana.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(anaThirdDialog);
    await fillPhone(anaThirdDialog, digits3);
    await openButton(anaThirdDialog).click();
    const anaThirdId = await expectConversationOpened(ana.page, ana.ui);
    const brunoThirdDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await chooseNewNumber(brunoThirdDialog);
    await fillPhone(brunoThirdDialog, digits3);
    await openButton(brunoThirdDialog).click();
    const brunoThirdId = await expectConversationOpened(bruno.page, bruno.ui);
    expect(brunoThirdId).not.toBe(anaThirdId);
    await sink.inbound.text(world.line.instance, {
        id: `act11-before-${randomUUID()}`,
        jid: jid3,
        pushName: "Routing Client",
        text: "customer before any outbound",
    });
    await expect
        .poll(
            async () => {
                const company = await listConversationsFor(
                    tools,
                    world.org,
                    world.users.manager.token,
                );
                const found = company.find(
                    (item) =>
                        String(item.external_peer ?? "").replace(/\D/g, "") === peer3 &&
                        !item.personal,
                );
                if (found === undefined) return false;
                const messages = await world.stack.api.request<{
                    items: Array<{ text?: string | null }>;
                }>(
                    "GET",
                    `/admin/v1/orgs/${world.org.id}/conversations/${encodeURIComponent(found.id)}/messages?limit=200`,
                    world.users.manager.token,
                );
                return messages.items.some(
                    (message) => message.text === "customer before any outbound",
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    expect(
        (await messagesAs(world, anaThirdId, world.users.ana.token)).some(
            (message) => message.text === "customer before any outbound",
        ),
    ).toBe(false);
    expect(
        (await messagesAs(world, brunoThirdId, world.users.bruno.token)).some(
            (message) => message.text === "customer before any outbound",
        ),
    ).toBe(false);
    await expect(messageItem(ana.page, "customer before any outbound")).toHaveCount(0);
    await expect(messageItem(bruno.page, "customer before any outbound")).toHaveCount(0);
});

test("[ACT-12] choosing a colleague opens and reuses the direct internal conversation", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act12");
    const ana = await openSession(loginAs, world, world.users.ana);
    const bruno = await openSession(loginAs, world, world.users.bruno);
    const brunoDialog = await openFromInbox(bruno.page, harness.baseUrl, world.org.id);
    await openPicker(brunoDialog);
    await expect(
        brunoDialog.getByRole("group", { name: t("activeContact.sectionTeam") }),
    ).toBeVisible({ timeout: 30_000 });
    const anaOption = brunoDialog.getByRole("option", { name: /Ana/ }).first();
    await expect(anaOption).toBeVisible({ timeout: 30_000 });
    await anaOption.click();
    await expect(
        brunoDialog.getByText(t("activeContact.colleagueBody").replace("{name}", "Ana")),
    ).toBeVisible({ timeout: 15_000 });
    await expect(brunoDialog.getByRole("textbox", { name: t("activeContact.fieldPhone") })).toHaveCount(0);
    await expect(brunoDialog.getByRole("radiogroup")).toHaveCount(0);
    await brunoDialog.getByRole("button", { name: t("activeContact.colleagueOpen") }).click();
    await expect(modal(bruno.page)).toBeHidden({ timeout: 30_000 });
    await expect
        .poll(() => new URL(bruno.page.url()).pathname, { timeout: 30_000 })
        .toMatch(/\/inbox\/internal\/[^/]+$/);
    const internalPath = new URL(bruno.page.url()).pathname;
    const internalId = internalPath.split("/").pop() ?? "";
    const chat = new InternalChatPage(bruno.page, harness.baseUrl);
    await expect(chat.composer()).toBeVisible({ timeout: 30_000 });
    await chat.sendMessage("hello ana from active contact");
    await expect(chat.messageText("hello ana from active contact")).toBeVisible({
        timeout: 30_000,
    });

    await chat.gotoList(world.org.id);
    await expect(chat.conversationLink("Ana")).toBeVisible({ timeout: 30_000 });
    await chat.openConversation("Ana");
    await chat.expectMessageVisible("hello ana from active contact");

    await chat.gotoList(world.org.id);
    await chat.newConversationButton().click();
    await expect(modal(bruno.page)).toBeVisible({ timeout: 15_000 });
    const againDialog = modal(bruno.page);
    await openPicker(againDialog);
    await againDialog.getByRole("option", { name: /Ana/ }).first().click();
    await againDialog.getByRole("button", { name: t("activeContact.colleagueOpen") }).click();
    await expect
        .poll(() => new URL(bruno.page.url()).pathname, { timeout: 30_000 })
        .toBe(internalPath);
    expect(internalId).not.toBe("");
    const listed = await api.request<{ items: Array<{ id: string }> }>(
        "GET",
        `/admin/v1/orgs/${world.org.id}/internal-conversations?limit=200`,
        world.users.bruno.token,
    );
    expect(listed.items.filter((item) => item.id === internalId)).toHaveLength(1);
    expect(listed.items).toHaveLength(1);
    await ana.page.goto(`${harness.baseUrl}/orgs/${world.org.id}/inbox/internal`);
    const anaChat = new InternalChatPage(ana.page, harness.baseUrl);
    await expect(anaChat.searchInput()).toBeVisible({ timeout: 30_000 });
    await expect(anaChat.conversationLink("Bruno")).toBeVisible({ timeout: 30_000 });
});

async function activeElementInfo(page: Page): Promise<{
    tag: string;
    role: string;
    name: string;
}> {
    return page.evaluate(() => {
        const active = document.activeElement as HTMLElement | null;
        if (active === null) {
            return { tag: "", role: "", name: "" };
        }
        const aria = active.getAttribute("aria-label") ?? "";
        const labelledBy = active.getAttribute("aria-labelledby");
        const labelledText =
            labelledBy === null
                ? ""
                : (document.getElementById(labelledBy)?.textContent ?? "").trim();
        const label = active.id
            ? (document.querySelector(`label[for="${CSS.escape(active.id)}"]`)?.textContent ??
              "")
            : "";
        const name =
            aria ||
            labelledText ||
            label.trim() ||
            (active.getAttribute("placeholder") ?? "") ||
            (active.textContent ?? "").trim().slice(0, 80);
        return {
            tag: active.tagName.toLowerCase(),
            role: active.getAttribute("role") ?? "",
            name,
        };
    });
}

async function tabUntil(
    page: Page,
    predicate: (info: { tag: string; role: string; name: string }) => boolean,
    maxTabs = 160,
): Promise<{ tag: string; role: string; name: string }> {
    const seen: string[] = [];
    for (let index = 0; index < maxTabs; index += 1) {
        const info = await activeElementInfo(page);
        if (predicate(info)) {
            return info;
        }
        if (seen.length < 40) {
            seen.push(`${info.tag}:${info.role}:${info.name}`);
        }
        if (info.role === "combobox" && info.name === t("shell.searchLabel")) {
            await page.keyboard.press("Escape");
        }
        await page.keyboard.press("Tab");
    }
    throw new Error(`focus did not reach the expected element with Tab: ${seen.join(" | ")}`);
}

async function expectNoHorizontalOverflow(page: Page, label: string): Promise<void> {
    const overflow = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
    }));
    expect(overflow.scrollWidth, label).toBeLessThanOrEqual(overflow.innerWidth);
}

test("[ACT-13] U1 keyboard-only flow and touch flows at 390 and 320 open a conversation without lateral scroll", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}) => {
    const tools = { api, harness, sink, identity };
    const world = await createWorld(tools, "act13");
    if (world.line === null) {
        throw new Error("the active contact line was not created");
    }
    const keyboard = await openSession(loginAs, world, world.users.ana);
    await keyboard.page.goto(`${harness.baseUrl}/orgs/${world.org.id}/inbox`);
    await expect(
        keyboard.page.getByRole("complementary", { name: t("inbox.workspaceListRegion") }),
    ).toBeVisible({ timeout: 30_000 });
    await keyboard.page.evaluate(() => {
        (document.activeElement as HTMLElement | null)?.blur();
    });
    await tabUntil(
        keyboard.page,
        (info) => info.tag === "button" && info.name === t("inbox.newConversation"),
    );
    await keyboard.page.keyboard.press("Enter");
    const keyboardDialog = modal(keyboard.page);
    await expect(keyboardDialog).toBeVisible({ timeout: 15_000 });
    await tabUntil(
        keyboard.page,
        (info) => info.tag === "button" && info.name === t("activeContact.infoTarget.aria"),
    );
    await keyboard.page.keyboard.press("Enter");
    const tooltip = keyboard.page.getByRole("tooltip");
    await expect(tooltip).toBeVisible({ timeout: 15_000 });
    await expect(tooltip).toContainText(t("activeContact.infoTarget"));
    await keyboard.page.keyboard.press("Escape");
    await expect(tooltip).toBeHidden({ timeout: 15_000 });
    await expect(keyboardDialog).toBeVisible();
    await tabUntil(
        keyboard.page,
        (info) =>
            info.role === "combobox" && info.name === t("activeContact.fieldTarget"),
    );
    const useNewNumber = keyboardDialog.getByRole("option", {
        name: new RegExp(escapeRegExp(t("activeContact.useNewNumber"))),
    });
    await expect(useNewNumber).toBeVisible({ timeout: 30_000 });
    await keyboard.page.keyboard.press("End");
    await keyboard.page.keyboard.press("Enter");
    const keyboardPhone = await activeElementInfo(keyboard.page);
    expect(keyboardPhone.name).toBe(t("activeContact.fieldPhone"));
    const keyboardDigits = newPersonalDigits(420);
    await keyboard.page.keyboard.type(keyboardDigits);
    await keyboard.page.keyboard.press("Enter");
    const keyboardConversationId = await expectConversationOpened(keyboard.page, keyboard.ui);
    expect(
        (await conversationAs(world, keyboardConversationId, world.users.ana.token)).assignee_id,
    ).toBe(world.users.ana.actorId);
    await keyboard.context.close();

    const touchProfiles: Array<{
        width: number;
        height: number;
        theme: "light" | "dark";
        seed: number;
    }> = [
        { width: 390, height: 844, theme: "light", seed: 421 },
        { width: 390, height: 844, theme: "dark", seed: 422 },
        { width: 320, height: 568, theme: "light", seed: 423 },
        { width: 320, height: 568, theme: "dark", seed: 424 },
    ];
    for (const profile of touchProfiles) {
        const session = await openSession(loginAs, world, world.users.ana, {
            viewport: { width: profile.width, height: profile.height },
            theme: profile.theme,
            touch: true,
        });
        await session.page.goto(`${harness.baseUrl}/orgs/${world.org.id}/inbox`);
        await expect(
            session.page.getByRole("complementary", { name: t("inbox.workspaceListRegion") }),
        ).toBeVisible({ timeout: 30_000 });
        await expect
            .poll(
                () =>
                    session.page.evaluate(() =>
                        document.documentElement.getAttribute("data-theme"),
                    ),
                { timeout: 15_000 },
            )
            .toBe(profile.theme);
        await session.page.locator("button.poph-inbox-head__new").first().tap();
        const touchDialog = modal(session.page);
        await expect(touchDialog).toBeVisible({ timeout: 15_000 });
        await expectNoHorizontalOverflow(session.page, `modal ${profile.width} ${profile.theme}`);
        await touchDialog
            .getByRole("combobox", { name: t("activeContact.fieldTarget") })
            .tap();
        const touchNewNumber = touchDialog.getByRole("option", {
            name: new RegExp(escapeRegExp(t("activeContact.useNewNumber"))),
        });
        await expect(touchNewNumber).toBeVisible({ timeout: 30_000 });
        await touchNewNumber.tap();
        const phone = touchDialog.getByRole("textbox", {
            name: t("activeContact.fieldPhone"),
        });
        await expect(phone).toBeVisible({ timeout: 15_000 });
        await phone.tap();
        await session.page.keyboard.type(newPersonalDigits(profile.seed));
        await expectNoHorizontalOverflow(session.page, `form ${profile.width} ${profile.theme}`);
        await touchDialog
            .getByRole("button", { name: t("activeContact.open") })
            .tap();
        const touchConversationId = await expectConversationOpened(session.page, session.ui);
        await expectNoHorizontalOverflow(
            session.page,
            `conversation ${profile.width} ${profile.theme}`,
        );
        expect(
            (await conversationAs(world, touchConversationId, world.users.ana.token))
                .assignee_id,
        ).toBe(world.users.ana.actorId);
        await session.context.close();
    }
});

test("[ACT-14] U2 modal states at 1440, 768, 390 and 320 in light and dark stay without lateral scroll", async ({
    api,
    harness,
    sink,
    identity,
    loginAs,
}, testInfo) => {
    const tools = { api, harness, sink, identity };
    const noLineWorld = await createWorld(tools, "act14-noline", {
        line: false,
        assistant: false,
    });
    const profiles: Array<{ width: number; height: number; theme: "light" | "dark" }> = [
        { width: 1440, height: 900, theme: "light" },
        { width: 1440, height: 900, theme: "dark" },
        { width: 768, height: 900, theme: "light" },
        { width: 768, height: 900, theme: "dark" },
        { width: 390, height: 844, theme: "light" },
        { width: 390, height: 844, theme: "dark" },
        { width: 320, height: 568, theme: "light" },
        { width: 320, height: 568, theme: "dark" },
    ];
    const captureDir = join(e2eOutDir(), "active-contact-captures");
    mkdirSync(captureDir, { recursive: true });
    for (const [index, profile] of profiles.entries()) {
        const label = `${profile.width}-${profile.theme}`;
        const world = await createWorld(tools, `act14-${label}`);
        if (world.line === null) {
            throw new Error("the active contact line was not created");
        }
        const session = await openSession(loginAs, world, world.users.ana, {
            viewport: { width: profile.width, height: profile.height },
            theme: profile.theme,
            touch: profile.width <= 390,
        });
        const existingDigits = newPersonalDigits(400 + index);
        const seeded = await httpCall(
            harness.baseUrl,
            "POST",
            `/admin/v1/orgs/${world.org.id}/active-contact`,
            world.users.ana.token,
            {
                target: { kind: "phone", phone: `+55${existingDigits}` },
                integration_id: world.line.integration.id,
                destination: { kind: "department", department_id: String(world.support.id) },
                existing: "reopen",
                with_assistant: false,
            },
        );
        expect(seeded.status, label).toBe(201);
        const maskSelector = [
            ".poph-ac__phone-input",
            ".poph-ac__selected-meta",
            ".poph-ac__existing-phone",
            ".poph-ac__existing-name",
            ".poph-target-picker__option-meta",
            ...(profile.width > 720
                ? [".poph-conv-item__name", ".poph-conv-item__preview"]
                : []),
        ].join(", ");
        const maskLocator = session.page.locator(maskSelector);
        const maskColor = profile.theme === "dark" ? "#151719" : "#f1f3f5";
        const capture = async (name: string): Promise<void> => {
            await session.page.waitForTimeout(150);
            await expectNoHorizontalOverflow(session.page, `${label} ${name}`);
            const file = join(captureDir, `${label}-${name}.png`);
            const body = await session.page.screenshot({
                path: file,
                mask: [maskLocator],
                maskColor,
            });
            await testInfo.attach(`active-contact-${label}-${name}.png`, {
                body,
                contentType: "image/png",
            });
        };
        const openAgain = async (): Promise<Locator> => {
            const dialogNow = await openFromInbox(
                session.page,
                harness.baseUrl,
                world.org.id,
            );
            await chooseNewNumber(dialogNow);
            return dialogNow;
        };
        const dialog = await openAgain();
        await capture("modal-default");
        const input = dialog.getByRole("textbox", { name: t("activeContact.fieldPhone") });
        await input.fill("119123");
        await openButton(dialog).click();
        await expect(dialog.getByRole("alert")).toContainText(t("activeContact.errorIncomplete"));
        await capture("incomplete");
        const invalidDigits = newPersonalDigits(450 + index);
        await setUnknownNumbers(sink, world.line.instance, [`55${invalidDigits}`]);
        await input.fill(invalidDigits);
        await openButton(dialog).click();
        await expect(dialog.getByRole("alert")).toContainText(t("activeContact.errorNotOnWhatsApp"));
        await capture("not-on-whatsapp");
        const unavailableDigits = newPersonalDigits(460 + index);
        await failNumberCheck(sink, world.line.instance, { status: 500, times: 1 });
        await input.fill(unavailableDigits);
        await openButton(dialog).click();
        await expect(dialog.getByText(t("activeContact.errorCheckUnavailable"))).toBeVisible({
            timeout: 30_000,
        });
        await capture("check-unavailable");
        await clearNumberCheckFailures(sink, world.line.instance);
        await input.fill(existingDigits);
        await openButton(dialog).click();
        await expect(existingCard(dialog)).toBeVisible({ timeout: 30_000 });
        await capture("existing-card");
        await closeModal(session.page, dialog);
        for (let extra = 0; extra < 12; extra += 1) {
            const usedDigits = newPersonalDigits(470 + index * 20 + extra);
            const checked = await httpCall(
                harness.baseUrl,
                "POST",
                `/admin/v1/orgs/${world.org.id}/active-contact/check`,
                world.users.ana.token,
                {
                    target: { kind: "phone", phone: `+55${usedDigits}` },
                    integration_id: world.line.integration.id,
                    destination: { kind: "personal" },
                },
            );
            expect([200, 429], `${label} extra check`).toContain(checked.status);
        }
        const rateDialog = await openAgain();
        await fillPhone(rateDialog, newPersonalDigits(480 + index));
        await openButton(rateDialog).click();
        await expect(rateDialog.getByText(t("activeContact.errorRateLimited"))).toBeVisible({
            timeout: 30_000,
        });
        await capture("rate-limited");
        await closeModal(session.page, rateDialog);
        if (sink.connectionUpdate === undefined) {
            throw new Error("the evolution sink client has no connection update control");
        }
        await sink.connectionUpdate(world.line.instance, "close");
        await waitForIntegrationState(world, world.line.integration.id, (state) =>
            state.connection_state !== "connected",
        );
        const disconnectedDialog = await openAgain();
        await fillPhone(disconnectedDialog, newPersonalDigits(490 + index));
        await openButton(disconnectedDialog).click();
        await expect(
            disconnectedDialog.getByText(t("activeContact.errorLineDisconnected")),
        ).toBeVisible({ timeout: 30_000 });
        await capture("line-disconnected");
        await session.context.close();

        const noLineSession = await openSession(loginAs, noLineWorld, noLineWorld.users.ana, {
            viewport: { width: profile.width, height: profile.height },
            theme: profile.theme,
            touch: profile.width <= 390,
        });
        const noLineDialog = await openFromInbox(
            noLineSession.page,
            harness.baseUrl,
            noLineWorld.org.id,
        );
        await chooseNewNumber(noLineDialog);
        await fillPhone(noLineDialog, newPersonalDigits(495 + index));
        await openButton(noLineDialog).click();
        await expect(noLineDialog.getByText(t("activeContact.noLineTitle"))).toBeVisible({
            timeout: 30_000,
        });
        await noLineSession.page.waitForTimeout(150);
        await expectNoHorizontalOverflow(noLineSession.page, `${label} no-line`);
        const noLineMask = noLineSession.page.locator(
            ".poph-ac__phone-input, .poph-target-picker__option-meta",
        );
        const noLineBody = await noLineSession.page.screenshot({
            path: join(captureDir, `${label}-no-line.png`),
            mask: [noLineMask],
            maskColor,
        });
        await testInfo.attach(`active-contact-${label}-no-line.png`, {
            body: noLineBody,
            contentType: "image/png",
        });
        await noLineSession.context.close();
    }
});
