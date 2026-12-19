import { randomUUID } from "node:crypto";
import {
    expect,
    test,
    uniquePart,
    userForRole,
    type E2eOrg,
    type IdentityClient,
    type SinkClient,
} from "../fixtures";
import { e2eOutDir, readRunJson } from "../fixtures/bridge";
import { t } from "../fixtures/i18n";
import {
    addDepartmentMembers,
    connectLine,
    createOwnersOrg,
    mintActorToken,
    pushSinkEndpoint,
    registerPushSubscriptionViaApi,
    uniqueJid,
    type OwnersStack,
} from "../fixtures/owners";
import { ApiClient } from "../harness/api";
import { startHarness, type Harness } from "../harness/poph";
import type { JsonRecord } from "../harness/seed";
import { startSseRecorder } from "../harness/sse-recorder";
import { NotificationsPage, readPushStub, setStubVisibility } from "../pages/notifications";
import { ShellPage } from "../pages/shell";
import type { E2eUser } from "../stubs/identity";
import {
    decryptPushPayload,
    generateSubscriptionKeys,
    type PushStubOptions,
} from "../stubs/push";

const MEMBER_ACTOR = "user:usr_e2e_member";
const OPERATOR_ACTOR = "user:usr_e2e_operator";
const OWNER_ACTOR = "user:usr_e2e_owner";

type NotificationsStack = OwnersStack & { harness: Harness };

let active: NotificationsStack | null = null;

function stack(): NotificationsStack {
    if (active === null) {
        throw new Error("the notifications isolated harness is not running");
    }
    return active;
}

test.beforeAll(async () => {
    const run = readRunJson(e2eOutDir());
    if (!run.binary || !run.llm || !run.sink || !run.identity) {
        throw new Error("the e2e run record is incomplete for the notifications stack");
    }
    const instance = await startHarness({
        binary: run.binary,
        llmUrl: run.llm.url,
        llmModel: run.llm.model,
        evolutionUrl: run.sink.proxyUrl,
        jwksFile: run.identity.jwksFile,
        issuer: run.identity.issuer,
        audience: run.identity.audience,
        modelsDir: null,
        assistant: true,
        plugins: false,
        outDir: run.outDir,
        popAuth: true,
    });
    active = {
        baseUrl: instance.baseUrl,
        globalToken: instance.globalToken,
        api: new ApiClient(instance.baseUrl),
        harness: instance,
    };
});

test.afterAll(async () => {
    const current = active;
    active = null;
    if (current !== null) {
        await current.harness.stop().catch(() => undefined);
    }
});

function memberUser(org: E2eOrg): E2eUser {
    return userForRole("operator", org.tenant, {
        sub: "usr_e2e_member",
        name: "E2E Member",
        email: "member@e2e.invalid",
        roles: ["operator"],
    });
}

function operatorUser(org: E2eOrg): E2eUser {
    return userForRole("operator", org.tenant, {
        sub: "usr_e2e_operator",
        name: "E2E Operator",
        email: "operator@e2e.invalid",
        roles: ["operator"],
    });
}

async function seedOrg(label: string): Promise<{ org: E2eOrg; department: JsonRecord }> {
    const current = stack();
    const created = await createOwnersOrg(current, label);
    await addDepartmentMembers(current, created.org, created.department.id, [
        OWNER_ACTOR,
        OPERATOR_ACTOR,
        MEMBER_ACTOR,
    ]);
    return created;
}

function pushOptions(
    keys: ReturnType<typeof generateSubscriptionKeys>,
    extra: Omit<PushStubOptions, "endpoint" | "permission" | "keys"> = {},
): Omit<PushStubOptions, "endpoint" | "permission"> {
    return { keys, ...extra };
}

async function lookupRegistered(
    current: NotificationsStack,
    org: E2eOrg,
    token: string,
    endpoint: string,
): Promise<{ registered: boolean; id: string | null }> {
    return current.api.request<{ registered: boolean; id: string | null }>(
        "POST",
        `/admin/v1/orgs/${org.id}/push/subscriptions/lookup`,
        token,
        { endpoint },
    );
}

async function notificationDecision(
    current: NotificationsStack,
    org: E2eOrg,
    token: string,
    seq: number,
): Promise<JsonRecord> {
    return current.api.request<JsonRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/notifications/events/${seq}`,
        token,
    );
}

async function enableFromPrompt(
    ui: NotificationsPage,
    current: NotificationsStack,
    org: E2eOrg,
    user: E2eUser,
    identity: IdentityClient,
    endpoint: string,
): Promise<void> {
    await expect(ui.prompt()).toBeVisible({ timeout: 30_000 });
    await ui.enableButton().click();
    const token = await mintActorToken(identity, org, user);
    await expect
        .poll(async () => (await lookupRegistered(current, org, token, endpoint)).registered, {
            timeout: 20_000,
        })
        .toBe(true);
}

function localizedContent(payload: JsonRecord): { title: string; body: string } {
    const department = typeof payload["department"] === "string" ? payload["department"] : "";
    const channel =
        payload["channel"] === "whatsapp"
            ? t("pwa.channelWhatsapp")
            : typeof payload["channel"] === "string"
              ? payload["channel"]
              : t("pwa.channelGeneric");
    if (payload["kind"] === "assignment.changed") {
        return {
            title: t("pwa.pushTitleAssigned", { department, channel }),
            body: t("pwa.pushBodyAssigned", { department, channel }),
        };
    }
    return {
        title: t("pwa.pushTitleMessage", { department, channel }),
        body: t("pwa.pushBodyMessage", { department, channel }),
    };
}

function inboundText(instance: string, sink: SinkClient, label: string, jid: string): Promise<void> {
    return sink.inbound.text(instance, {
        id: `${label}-${randomUUID()}`,
        text: `${label} inbound ${uniquePart()}`,
        jid,
        pushName: `Notify Contact ${uniquePart()}`,
    });
}

test("[NOT-01] compact prompt appears on the Inbox and enable from the click gesture registers the subscription @notifications", async ({
    loginAs,
    identity,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not01");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not01");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await expect(ui.promptCard()).toBeVisible({ timeout: 30_000 });
    const cardBox = await ui.promptCard().boundingBox();
    expect(cardBox).not.toBeNull();
    expect(cardBox?.width ?? 0).toBeLessThanOrEqual(320);
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(ui.promptStrip()).toBeVisible({ timeout: 10_000 });
    const stripBox = await ui.promptStrip().boundingBox();
    expect(stripBox).not.toBeNull();
    expect(stripBox?.height ?? 0).toBeLessThanOrEqual(56);
    const before = await readPushStub(page);
    expect(before.permissionRequests).toHaveLength(0);
    await ui.enableButton().click();
    await expect
        .poll(async () => (await readPushStub(page)).permissionRequests.length, { timeout: 10_000 })
        .toBe(1);
    const after = await readPushStub(page);
    const request = after.permissionRequests[0];
    expect(request).toBeDefined();
    expect(request?.inClick).toBe(true);
    expect(request?.userActivation).toBe(true);
    const token = await mintActorToken(identity, org, memberUser(org));
    await expect
        .poll(async () => (await lookupRegistered(current, org, token, endpoint)).registered, {
            timeout: 20_000,
        })
        .toBe(true);
    await expect(ui.prompt()).toHaveCount(0);
    await expect.poll(async () => (await readPushStub(page)).subscribeCalls, { timeout: 10_000 }).toBe(
        1,
    );
});

test("[NOT-02] settings dialog test push reaches the push sink as a test notification @notifications", async ({
    loginAs,
    identity,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not02");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not02");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await enableFromPrompt(ui, current, org, memberUser(org), identity, endpoint);
    await ui.openSettings();
    await expect(ui.dialog()).toBeVisible({ timeout: 15_000 });
    await expect(ui.statusLabel()).toHaveText(t("notifications.statusActive"), { timeout: 15_000 });
    await ui.testButton().click();
    await expect(ui.feedback()).toHaveText(t("notifications.testSent"), { timeout: 20_000 });
    await expect.poll(() => pushSink.count(endpoint), { timeout: 20_000 }).toBe(1);
    const records = await pushSink.records(endpoint);
    expect(records).toHaveLength(1);
    const record = records[0];
    if (record === undefined) {
        throw new Error("expected one test push record");
    }
    const payload = decryptPushPayload(record, keys);
    expect(payload["version"]).toBe(1);
    expect(payload["kind"]).toBe("test");
    expect(payload["org_id"]).toBe(org.id);
    await ui.closeSettings();
});

test("[NOT-03] hidden Console receives one Web Push for an inbound message and shows no page notification @notifications", async ({
    loginAs,
    identity,
    sink,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not03");
    const line = await connectLine(current, org, sink, { label: "not03", ownerActorId: MEMBER_ACTOR });
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not03");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await enableFromPrompt(ui, current, org, memberUser(org), identity, endpoint);
    await setStubVisibility(page, { hidden: true, focused: false });
    await page.waitForTimeout(500);
    const before = await readPushStub(page);
    expect(before.notifications).toHaveLength(0);
    const marker = `not03 inbound ${uniquePart()}`;
    await sink.inbound.text(line.instance, {
        id: `not03-${randomUUID()}`,
        text: marker,
        jid: uniqueJid(),
        pushName: `Push Contact ${uniquePart()}`,
    });
    await expect.poll(() => pushSink.count(endpoint), { timeout: 20_000 }).toBe(1);
    await page.waitForTimeout(1_500);
    expect(await pushSink.count(endpoint)).toBe(1);
    const records = await pushSink.records(endpoint);
    expect(records).toHaveLength(1);
    const record = records[0];
    if (record === undefined) {
        throw new Error("expected one Web Push delivery");
    }
    const payload = decryptPushPayload(record, keys);
    expect(payload["version"]).toBe(1);
    expect(payload["kind"]).toBe("message.created");
    expect(payload["org_id"]).toBe(org.id);
    expect(typeof payload["conversation_id"]).toBe("string");
    expect(payload["url"]).toBe(`/orgs/${org.id}/inbox/${String(payload["conversation_id"])}`);
    expect(JSON.stringify(payload)).not.toContain(marker);
    const after = await readPushStub(page);
    expect(after.notifications).toHaveLength(0);
    expect(after.shownNotifications).toHaveLength(0);
    expect(after.chimes.length).toBeGreaterThanOrEqual(1);
});

test("[NOT-04] page-only mode delivers one localized Notification while hidden and only chimes while focused @notifications", async ({
    loginAs,
    identity,
    sink,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not04");
    const line = await connectLine(current, org, sink, { label: "not04", ownerActorId: MEMBER_ACTOR });
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not04");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys, { noPushManager: true, noServiceWorkerRegistration: true }),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const recorder = await startSseRecorder({
        baseUrl: current.baseUrl,
        orgId: org.id,
        token: memberToken,
    });
    try {
        await ui.gotoInbox(org.id);
        await expect(ui.prompt()).toBeVisible({ timeout: 30_000 });
        await ui.enableButton().click();
        await expect
            .poll(async () => (await readPushStub(page)).permissionRequests.length, {
                timeout: 10_000,
            })
            .toBe(1);
        await expect(ui.prompt()).toHaveCount(0);
        const enabled = await readPushStub(page);
        expect(enabled.subscribeCalls).toBe(0);
        await setStubVisibility(page, { hidden: true, focused: false });
        await page.waitForTimeout(500);
        await inboundText(line.instance, sink, "not04-hidden", uniqueJid());
        await expect
            .poll(async () => (await readPushStub(page)).notifications.length, { timeout: 20_000 })
            .toBe(1);
        const hiddenEvent = await recorder.waitFor(
            "message.created",
            (item) => item.conversation_id !== null,
            10_000,
        );
        const decision = await notificationDecision(current, org, memberToken, hiddenEvent.seq);
        expect(decision["notify"]).toBe(true);
        const payload = decision["notification"] as JsonRecord;
        const expected = localizedContent(payload);
        const hiddenState = await readPushStub(page);
        const notification = hiddenState.notifications[0];
        if (notification === undefined) {
            throw new Error("expected one page notification while hidden");
        }
        expect(notification.title).toBe(expected.title);
        expect(notification.body).toBe(expected.body);
        expect(notification.silent).toBe(true);
        expect(hiddenState.shownNotifications).toHaveLength(0);
        expect(hiddenState.chimes.length).toBeGreaterThanOrEqual(1);
        const chimesAfterHidden = hiddenState.chimes.length;
        await setStubVisibility(page, { hidden: false, focused: true });
        await inboundText(line.instance, sink, "not04-focused", uniqueJid());
        const focusedEvent = await recorder.waitFor(
            "message.created",
            (item) =>
                item.conversation_id !== null &&
                item.conversation_id !== hiddenEvent.conversation_id,
            20_000,
        );
        expect(focusedEvent.seq).toBeGreaterThan(hiddenEvent.seq);
        await expect
            .poll(async () => (await readPushStub(page)).chimes.length, { timeout: 10_000 })
            .toBeGreaterThan(chimesAfterHidden);
        await page.waitForTimeout(1_000);
        const focusedState = await readPushStub(page);
        expect(focusedState.notifications).toHaveLength(1);
        expect(focusedState.shownNotifications).toHaveLength(0);
        expect(focusedState.chimes.length).toBeGreaterThan(chimesAfterHidden);
        expect(await pushSink.count(endpoint)).toBe(0);
    } finally {
        await recorder.stop().catch(() => undefined);
    }
});

test("[NOT-05] Brave push rejection shows Brave guidance and the page-only state @notifications", async ({
    loginAs,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not05");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not05");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys, {
            brave: true,
            subscribeFailure: {
                name: "AbortError",
                message: "Registration failed - push service error",
            },
        }),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await expect(ui.prompt()).toBeVisible({ timeout: 30_000 });
    await ui.enableButton().click();
    await expect(ui.prompt()).toHaveCount(0);
    await expect
        .poll(async () => (await readPushStub(page)).subscribeCalls, { timeout: 10_000 })
        .toBeGreaterThanOrEqual(1);
    const stub = await readPushStub(page);
    expect(stub.subscriptionActive).toBe(false);
    await ui.openSettings();
    await expect(ui.dialog()).toBeVisible({ timeout: 15_000 });
    await expect(ui.statusLabel()).toHaveText(t("notifications.statusActivePage"), {
        timeout: 20_000,
    });
    await expect(ui.guidance("notifications.guidanceBravePush")).toBeVisible({ timeout: 20_000 });
    await expect(ui.guidance("notifications.guidancePageOnly")).toBeVisible();
});

test("[NOT-06] denied permission shows guidance in the dialog and no prompt on the Inbox @notifications", async ({
    loginAs,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not06");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not06");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "denied",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await ui.waitForShell();
    await expect(ui.prompt()).toHaveCount(0);
    await ui.openSettings();
    await expect(ui.dialog()).toBeVisible({ timeout: 15_000 });
    await expect(ui.statusLabel()).toHaveText(t("notifications.statusBlocked"), { timeout: 15_000 });
    await expect(ui.guidance("notifications.guidanceDeniedChrome")).toBeVisible({
        timeout: 15_000,
    });
    await expect(ui.deviceSwitch()).toBeDisabled();
});

test("[NOT-07] turning notifications off removes only this organization's subscription row @notifications", async ({
    loginAs,
    identity,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not07");
    const other = await createOwnersOrg(current, "not07-other");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not07");
    await pushSink.reset(endpoint);
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const otherToken = await mintActorToken(identity, other.org, memberUser(other.org));
    await registerPushSubscriptionViaApi(current, other.org, otherToken, endpoint, keys);
    expect((await lookupRegistered(current, other.org, otherToken, endpoint)).registered).toBe(true);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await enableFromPrompt(ui, current, org, memberUser(org), identity, endpoint);
    expect((await lookupRegistered(current, org, memberToken, endpoint)).registered).toBe(true);
    await ui.openSettings();
    await expect(ui.dialog()).toBeVisible({ timeout: 15_000 });
    const deviceSwitch = ui.deviceSwitch();
    await expect(deviceSwitch).toBeChecked({ timeout: 15_000 });
    await deviceSwitch.click();
    await expect(deviceSwitch).not.toBeChecked({ timeout: 10_000 });
    await expect(ui.statusLabel()).toHaveText(t("notifications.statusOff"), { timeout: 15_000 });
    await expect
        .poll(async () => (await lookupRegistered(current, org, memberToken, endpoint)).registered, {
            timeout: 15_000,
        })
        .toBe(false);
    expect((await lookupRegistered(current, other.org, otherToken, endpoint)).registered).toBe(true);
    const stub = await readPushStub(page);
    expect(stub.unsubscribeCalls).toBe(0);
    expect(stub.subscriptionActive).toBe(true);
});

test("[NOT-08] sign-out removes the actor's subscription row and another actor does not inherit it @notifications", async ({
    loginAs,
    identity,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not08");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not08");
    await pushSink.reset(endpoint);
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await enableFromPrompt(ui, current, org, memberUser(org), identity, endpoint);
    expect((await lookupRegistered(current, org, memberToken, endpoint)).registered).toBe(true);
    const shell = new ShellPage(page, current.baseUrl);
    await shell.openAccountMenu();
    await shell.menuItem(t("shell.accountSignOut")).click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/login");
    await expect
        .poll(async () => (await lookupRegistered(current, org, memberToken, endpoint)).registered, {
            timeout: 15_000,
        })
        .toBe(false);
    const signedOut = await readPushStub(page);
    expect(signedOut.unsubscribeCalls).toBe(0);
    expect(signedOut.subscriptionActive).toBe(true);
    const operatorToken = await mintActorToken(identity, org, operatorUser(org));
    const secondContext = await loginAs("operator", operatorUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "granted",
        push: pushOptions(keys),
    });
    const secondPage = await secondContext.newPage();
    const secondUi = new NotificationsPage(secondPage, current.baseUrl);
    await secondUi.gotoInbox(org.id);
    await secondUi.waitForShell();
    await expect(secondUi.prompt()).toBeVisible({ timeout: 15_000 });
    expect((await lookupRegistered(current, org, operatorToken, endpoint)).registered).toBe(false);
    const secondStub = await readPushStub(secondPage);
    expect(secondStub.subscribeCalls).toBe(0);
});

test("[NOT-09] non-target operator gets notify false and no notification @notifications", async ({
    loginAs,
    identity,
    sink,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not09");
    const line = await connectLine(current, org, sink, { label: "not09", ownerActorId: MEMBER_ACTOR });
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not09");
    await pushSink.reset(endpoint);
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const operatorToken = await mintActorToken(identity, org, operatorUser(org));
    const recorder = await startSseRecorder({
        baseUrl: current.baseUrl,
        orgId: org.id,
        token: memberToken,
    });
    try {
        const context = await loginAs("operator", operatorUser(org), {
            org,
            baseUrl: current.baseUrl,
            pushEndpoint: endpoint,
            pushPermission: "default",
            push: pushOptions(keys),
        });
        const page = await context.newPage();
        const ui = new NotificationsPage(page, current.baseUrl);
        await ui.gotoInbox(org.id);
        await ui.waitForShell();
        await expect(ui.prompt()).toBeVisible({ timeout: 15_000 });
        await ui.dismissButton().click();
        await expect(ui.prompt()).toHaveCount(0);
        await setStubVisibility(page, { hidden: true, focused: false });
        await page.waitForTimeout(500);
        await inboundText(line.instance, sink, "not09", uniqueJid());
        const event = await recorder.waitFor(
            "message.created",
            (item) => item.conversation_id !== null,
            20_000,
        );
        const memberDecision = await notificationDecision(current, org, memberToken, event.seq);
        expect(memberDecision["notify"]).toBe(true);
        const operatorDecision = await notificationDecision(current, org, operatorToken, event.seq);
        expect(operatorDecision).toEqual({ notify: false });
        const unknownDecision = await notificationDecision(
            current,
            org,
            operatorToken,
            event.seq + 100_000,
        );
        expect(unknownDecision).toEqual({ notify: false });
        await page.waitForTimeout(2_000);
        const stub = await readPushStub(page);
        expect(stub.notifications).toHaveLength(0);
        expect(stub.shownNotifications).toHaveLength(0);
        expect(stub.chimes).toHaveLength(0);
        expect(await pushSink.count(endpoint)).toBe(0);
    } finally {
        await recorder.stop().catch(() => undefined);
    }
});

test("[NOT-10] insecure context shows the secure address state in the dialog and no prompt @notifications", async ({
    loginAs,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("not10");
    const keys = generateSubscriptionKeys();
    const endpoint = await pushSinkEndpoint(pushSink, "not10");
    await pushSink.reset(endpoint);
    const context = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: endpoint,
        pushPermission: "default",
        push: pushOptions(keys, { insecureContext: true }),
    });
    const page = await context.newPage();
    const ui = new NotificationsPage(page, current.baseUrl);
    await ui.gotoInbox(org.id);
    await ui.waitForShell();
    expect(await page.evaluate(() => window.isSecureContext)).toBe(false);
    await expect(ui.prompt()).toHaveCount(0);
    await ui.openSettings();
    await expect(ui.dialog()).toBeVisible({ timeout: 15_000 });
    await expect(ui.statusLabel()).toHaveText(t("notifications.statusInsecure"), { timeout: 15_000 });
    await expect(ui.guidance("notifications.guidanceInsecure")).toBeVisible({ timeout: 15_000 });
    await expect(ui.deviceSwitch()).toBeDisabled();
});
