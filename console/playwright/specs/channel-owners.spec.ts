import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
    expect,
    test,
    userForRole,
    uniquePart,
    type E2eOrg,
    type IdentityClient,
    type SinkClient,
} from "../fixtures";
import type { E2eUser } from "../stubs/identity";
import { t } from "../fixtures/i18n";
import { e2eOutDir, readRunJson } from "../fixtures/bridge";
import {
    addDepartmentMembers,
    connectLine,
    createOwnersOrg,
    effectiveInstanceName,
    getConversation,
    getOrgIntegration,
    listMessages,
    listOrgIntegrations,
    listTurns,
    mintActorToken,
    offboardActor,
    pushSinkEndpoint,
    readPushKey,
    registerPushSubscriptionViaApi,
    seedOwnersAssistant,
    setSinkOwner,
    uniqueJid,
    uniquePhone,
    waitForConversation,
    type ConversationRecord,
    type OrgIntegrationRecord,
    type OwnersStack,
} from "../fixtures/owners";
import { ApiClient, ApiError } from "../harness/api";
import { startHarness, type Harness } from "../harness/poph";
import type { JsonRecord } from "../harness/seed";
import { startSseRecorder } from "../harness/sse-recorder";
import { ChannelsPage } from "../pages/channels";
import { InboxPage } from "../pages/inbox";
import { WhatsappConversationPage } from "../pages/inbox-whatsapp";
import { WhatsappPage } from "../pages/onboarding";
import { TeamPage } from "../pages/team";
import { formatPhone } from "../../src/i18n/format";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PDF_BYTES = readFileSync(join(ASSETS_DIR, "tiny.pdf"));

type OwnersStackWithHarness = OwnersStack & { harness: Harness };

let active: OwnersStackWithHarness | null = null;

function stack(): OwnersStackWithHarness {
    if (active === null) {
        throw new Error("the owners isolated harness is not running");
    }
    return active;
}

test.beforeAll(async () => {
    const run = readRunJson(e2eOutDir());
    if (!run.binary || !run.llm || !run.sink || !run.identity) {
        throw new Error("the e2e run record is incomplete for the owners stack");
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

async function seedOrg(label: string): Promise<{ org: E2eOrg; department: JsonRecord }> {
    const current = stack();
    const created = await createOwnersOrg(current, label);
    await addDepartmentMembers(current, created.org, created.department.id, [
        "user:usr_e2e_owner",
        "user:usr_e2e_operator",
        "user:usr_e2e_member",
    ]);
    return created;
}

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

function managerUser(org: E2eOrg): E2eUser {
    return userForRole("manager", org.tenant, {
        sub: "usr_e2e_manager",
        name: "E2E Manager",
        email: "manager@e2e.invalid",
        roles: ["manager"],
    });
}

function ownerUser(org: E2eOrg): E2eUser {
    return userForRole("owner", org.tenant, {
        sub: "usr_e2e_owner",
        name: "E2E Owner",
        email: "owner@e2e.invalid",
        roles: ["owner"],
    });
}

async function findLine(
    org: E2eOrg,
    predicate: (integration: OrgIntegrationRecord) => boolean,
    timeout = 30_000,
): Promise<OrgIntegrationRecord> {
    const current = stack();
    let found: OrgIntegrationRecord | null = null;
    await expect
        .poll(
            async () => {
                const items = await listOrgIntegrations(current, org);
                found = items.find(predicate) ?? null;
                return found !== null;
            },
            { timeout },
        )
        .toBe(true);
    if (found === null) {
        throw new Error("integration was not found");
    }
    return found;
}

async function outboundCount(
    sink: SinkClient,
    instance: string,
    match: (record: { kind: string; text?: string; fileName?: string; reaction?: string }) => boolean,
): Promise<number> {
    const records = await sink.outbound(instance);
    return records.filter(match).length;
}

async function registerNotifications(
    page: import("@playwright/test").Page,
    current: OwnersStackWithHarness,
    org: E2eOrg,
    identity: IdentityClient,
    user: E2eUser,
    endpoint: string,
): Promise<void> {
    await page.goto(`${current.baseUrl}/orgs/${org.id}/inbox`);
    const prompt = page.locator(".poph-notify-prompt");
    await expect(prompt).toBeVisible({ timeout: 30_000 });
    await prompt
        .getByRole("button", { name: t("notifications.promptEnable"), exact: true })
        .click();
    const token = await mintActorToken(identity, org, user);
    await expect
        .poll(
            async () => {
                const result = await current.api.request<{ registered: boolean }>(
                    "POST",
                    `/admin/v1/orgs/${org.id}/push/subscriptions/lookup`,
                    token,
                    { endpoint },
                );
                return result.registered;
            },
            { timeout: 20_000 },
        )
        .toBe(true);
}

test("[OWN-01] member line from channels, step 3 test card and duplicate number naming @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
}) => {
    const current = stack();
    const { org, department } = await seedOrg("own01");
    const assistant = await seedOwnersAssistant(current, org, department.id, "own01");
    const assistantName = String(assistant.name);
    const seededPhone = uniquePhone();
    const seededLine = await connectLine(current, org, sink, {
        label: "own01-seed",
        agentId: String(assistant.id),
        phone: seededPhone,
    });
    const ownerContext = await loginAs("owner", undefined, { org, baseUrl: current.baseUrl });
    const page = await ownerContext.newPage();
    const channels = new ChannelsPage(page, current.baseUrl);
    await channels.goto(org.id);
    await expect(channels.whatsappHeading()).toBeVisible({ timeout: 30_000 });
    const whatsapp = new WhatsappPage(page, current.baseUrl);
    await channels.startWhatsappConnection();
    await expect(whatsapp.teamMembersGroup()).toBeVisible({ timeout: 30_000 });
    await expect(whatsapp.memberOption("E2E Member")).toBeVisible({ timeout: 15_000 });
    await whatsapp.memberOption("E2E Member").click();
    await expect(whatsapp.memberOption("E2E Member")).toHaveAttribute("aria-pressed", "true");
    await whatsapp.nextDeviceButton().click();
    await whatsapp.expectQrVisible(60_000);
    const memberLine = await findLine(org, (item) => item.owner_actor_id === "user:usr_e2e_member");
    const memberInstance = effectiveInstanceName(memberLine);
    const memberPhone = uniquePhone();
    await setSinkOwner(sink, memberInstance, memberPhone);
    await sink.open(memberInstance);
    await whatsapp.expectMemberConnected("E2E Member", 60_000);
    await expect(whatsapp.openConversationsButton()).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText(t("whatsapp.testSimulationTitle"))).toHaveCount(0);
    let connectedMember: OrgIntegrationRecord | null = null;
    await expect
        .poll(
            async () => {
                connectedMember = await getOrgIntegration(current, org, memberLine.id);
                const config = connectedMember.configuration ?? {};
                const phone = typeof config["phone"] === "string" ? config["phone"].replace(/\D/g, "") : "";
                return `${connectedMember.connection_state}|${connectedMember.owner_kind}|${connectedMember.owner_actor_id}|${String(connectedMember.agent_id)}|${phone}`;
            },
            { timeout: 30_000 },
        )
        .toBe(`connected|member|user:usr_e2e_member|null|${memberPhone}`);
    await whatsapp.finishButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/channels`);
    await expect(channels.memberOwnerName("E2E Member")).toBeVisible({ timeout: 30_000 });
    await expect(channels.agentOwnerChip(assistantName)).toBeVisible({ timeout: 15_000 });
    await channels.startWhatsappConnection();
    await expect(whatsapp.agentOption(assistantName)).toBeVisible({ timeout: 30_000 });
    await whatsapp.agentOption(assistantName).click();
    await expect(whatsapp.agentOption(assistantName)).toHaveAttribute("aria-pressed", "true");
    await whatsapp.nextDeviceButton().click();
    await whatsapp.expectQrVisible(60_000);
    const secondLine = await findLine(
        org,
        (item) =>
            item.agent_id === String(assistant.id) &&
            item.id !== memberLine.id &&
            item.id !== seededLine.integration.id,
    );
    const secondInstance = effectiveInstanceName(secondLine);
    await setSinkOwner(sink, secondInstance, memberPhone);
    await sink.open(secondInstance);
    await expect(whatsapp.conflictAlert()).toBeVisible({ timeout: 60_000 });
    const expectedChannel = t("channels.memberLineName", { name: "E2E Member" });
    const expectedText = t("whatsapp.numberInUseSameOrg", {
        phone: formatPhone(memberPhone),
        channel: expectedChannel,
    });
    await expect(whatsapp.conflictAlert()).toContainText(expectedChannel);
    await expect(whatsapp.conflictAlert()).toContainText(expectedText);
    await whatsapp.disconnectDuplicateButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/channels`);
    const remaining = await listOrgIntegrations(current, org);
    expect(remaining.some((item) => item.id === secondLine.id)).toBe(false);
    const memberAfter = await getOrgIntegration(current, org, memberLine.id);
    expect(memberAfter.connection_state).toBe("connected");
    expect(memberAfter.owner_kind).toBe("member");
    expect(memberAfter.owner_actor_id).toBe("user:usr_e2e_member");
    expect(remaining.some((item) => item.id === memberLine.id)).toBe(true);
});

test("[OWN-02] team connect whatsapp preselects the member and channels of name modal lists it @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
}) => {
    const current = stack();
    const { org } = await seedOrg("own02");
    const ownerContext = await loginAs("owner", undefined, { org, baseUrl: current.baseUrl });
    const teamPage = await ownerContext.newPage();
    const team = new TeamPage(teamPage, current.baseUrl);
    await team.goto(org.id);
    const menu = await team.openActions("member@e2e.invalid", "E2E Member");
    await team.clickMenuItem(menu, t("directoryCompany.connectWhatsappAction"));
    const whatsapp = new WhatsappPage(teamPage, current.baseUrl);
    await expect(
        teamPage.getByRole("heading", { name: t("whatsapp.connectTitle"), exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    await expect(whatsapp.memberOption("E2E Member")).toBeVisible({ timeout: 30_000 });
    await expect(whatsapp.memberOption("E2E Member")).toHaveAttribute("aria-pressed", "true");
    await whatsapp.nextDeviceButton().click();
    await whatsapp.expectQrVisible(60_000);
    const memberLine = await findLine(org, (item) => item.owner_actor_id === "user:usr_e2e_member");
    const instance = effectiveInstanceName(memberLine);
    const phone = uniquePhone();
    await setSinkOwner(sink, instance, phone);
    await sink.open(instance);
    await expect(whatsapp.testHeading()).toBeVisible({ timeout: 60_000 });
    await expect(whatsapp.connectedMemberBanner("E2E Member")).toBeVisible({ timeout: 15_000 });
    await expect(whatsapp.finishToTeamButton()).toBeVisible({ timeout: 15_000 });
    await whatsapp.finishToTeamButton().click();
    await expect
        .poll(() => teamPage.url(), { timeout: 30_000 })
        .toMatch(new RegExp(`/orgs/${org.id}/(?:users|usuarios)$`));
    await expect(
        teamPage.getByRole("heading", { name: t("shell.navTeam"), exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    const dialog = await team.openMemberChannels("member@e2e.invalid", "E2E Member");
    const row = dialog.locator('.poph-ch-member-channels__row').filter({ hasText: formatPhone(phone) });
    await expect(row).toBeVisible({ timeout: 30_000 });
    await expect(row.getByText(t("channels.statusConnected"), { exact: true })).toBeVisible({
        timeout: 15_000,
    });
    await dialog.getByRole("button", { name: t("whatsapp.close"), exact: true }).first().click();
    await expect(dialog).toBeHidden({ timeout: 15_000 });
    const countBefore = (await listOrgIntegrations(current, org)).length;
    const menuAgain = await team.openActions("member@e2e.invalid", "E2E Member");
    await team.clickMenuItem(menuAgain, t("directoryCompany.connectWhatsappAction"));
    await expect(whatsapp.memberOption("E2E Member")).toBeVisible({ timeout: 30_000 });
    await expect(whatsapp.backToTeamButton()).toBeVisible({ timeout: 15_000 });
    await whatsapp.backToTeamButton().click();
    await expect
        .poll(() => teamPage.url(), { timeout: 30_000 })
        .toMatch(new RegExp(`/orgs/${org.id}/(?:users|usuarios)$`));
    await expect(
        teamPage.getByRole("heading", { name: t("shell.navTeam"), exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    expect((await listOrgIntegrations(current, org)).length).toBe(countBefore);
});

test("[OWN-03] inbound on a member line stays out of comigo, raises the mine title and the Internas counter, with zero turns @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    llm,
    identity,
}) => {
    const current = stack();
    const { org } = await seedOrg("own03");
    const line = await connectLine(current, org, sink, {
        label: "own03",
        ownerActorId: "user:usr_e2e_member",
    });
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const memberContext = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const page = await memberContext.newPage();
    const inbox = new InboxPage(page, current.baseUrl);
    await page.goto(`${current.baseUrl}/orgs/${org.id}/inbox?scope=mine`);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    const outboundBefore = (await sink.outbound(line.instance)).length;
    const marker = `own03 inbound ${uniquePart()}`;
    const jid = uniqueJid();
    await sink.inbound.text(line.instance, {
        id: `own03-${randomUUID()}`,
        text: marker,
        jid,
        pushName: `Owner Contact ${uniquePart()}`,
    });
    const conversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === line.integration.id,
        30_000,
        memberToken,
    );
    expect(conversation.status).toBe("transferred");
    expect(conversation.assignee_id).toBe("user:usr_e2e_member");
    expect(conversation.agent_id).toBeNull();
    expect(conversation.target_department_id).toBeNull();
    expect(conversation.channel_owner_actor_id).toBe("user:usr_e2e_member");
    expect(await listTurns(current, org, conversation.id, memberToken)).toHaveLength(0);
    await expect(inbox.preview(marker)).toHaveCount(0);
    await expect.poll(() => page.title(), { timeout: 10_000 }).toMatch(/^\(1\) /);
    const internal = page.getByRole("link", {
        name: new RegExp(`^${t("shell.navInternal")}`),
    });
    await expect(internal).toContainText("1", { timeout: 30_000 });
    const atendimento = page.getByRole("link", {
        name: new RegExp(`^${t("shell.navInbox")}`),
    });
    await expect(atendimento.locator(".poph-navrail__count")).toHaveCount(0);
    await page.waitForTimeout(800);
    expect(
        (await llm.requests()).filter((request) =>
            JSON.stringify(request.messages).includes(marker),
        ),
    ).toHaveLength(0);
    expect((await sink.outbound(line.instance)).length).toBe(outboundBefore);
    expect(await listTurns(current, org, conversation.id, memberToken)).toHaveLength(0);
});

test("[PCH-E2E-01] Atendimento scopes and rail counters exclude personal lines @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
}, testInfo) => {
    const current = stack();
    const { org, department } = await seedOrg("pch01");
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const assistant = await seedOwnersAssistant(current, org, department.id, "pch01");
    const companyLine = await connectLine(current, org, sink, {
        label: "pch01-company",
        agentId: String(assistant.id),
    });
    const personalLine = await connectLine(current, org, sink, {
        label: "pch01-personal",
        ownerActorId: "user:usr_e2e_member",
    });
    const companyMarker = `pch01 company ${uniquePart()}`;
    const personalMarker = `pch01 personal ${uniquePart()}`;
    await sink.inbound.text(companyLine.instance, {
        id: `pch01-company-${randomUUID()}`,
        text: companyMarker,
        jid: uniqueJid(),
        pushName: `Company Contact ${uniquePart()}`,
    });
    await sink.inbound.text(personalLine.instance, {
        id: `pch01-personal-${randomUUID()}`,
        text: personalMarker,
        jid: uniqueJid(),
        pushName: `Personal Contact ${uniquePart()}`,
    });
    const companyConversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === companyLine.integration.id,
    );
    const personalConversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === personalLine.integration.id,
        30_000,
        memberToken,
    );
    expect(companyConversation.channel_owner_actor_id ?? null).toBeNull();
    expect(personalConversation.channel_owner_actor_id).toBe("user:usr_e2e_member");
    const memberContext = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const page = await memberContext.newPage();
    const inbox = new InboxPage(page, current.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await expect(inbox.preview(companyMarker)).toBeVisible({ timeout: 30_000 });
    await expect(inbox.preview(personalMarker)).toHaveCount(0);
    const atendimento = page.getByRole("link", {
        name: new RegExp(`^${t("shell.navInbox")}`),
    });
    await expect(atendimento).toContainText("1", { timeout: 30_000 });
    const internal = page.getByRole("link", {
        name: new RegExp(`^${t("shell.navInternal")}`),
    });
    await expect(internal).toContainText("1", { timeout: 30_000 });
    await page.screenshot({
        path: join(e2eOutDir(), `pch-e2e-01-${testInfo.project.name}.png`),
    });
});

test("[OWN-04] owner push subscription receives one encrypted web push and other operators none @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
    pushSink,
}) => {
    const current = stack();
    const { org } = await seedOrg("own04");
    const line = await connectLine(current, org, sink, {
        label: "own04",
        ownerActorId: "user:usr_e2e_member",
    });
    const key = await readPushKey(current, org);
    expect(key.enabled).toBe(true);
    expect(typeof key.public_key).toBe("string");
    expect((key.public_key ?? "").length).toBeGreaterThan(20);
    const ownerEndpoint = await pushSinkEndpoint(pushSink, "owner");
    const otherEndpoint = await pushSinkEndpoint(pushSink, "other");
    await pushSink.reset(ownerEndpoint);
    await pushSink.reset(otherEndpoint);
    const memberContext = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
        pushEndpoint: ownerEndpoint,
        pushPermission: "default",
    });
    const memberPage = await memberContext.newPage();
    await registerNotifications(memberPage, current, org, identity, memberUser(org), ownerEndpoint);
    const otherToken = await mintActorToken(identity, org, operatorUser(org));
    await registerPushSubscriptionViaApi(current, org, otherToken, otherEndpoint);
    const marker = `own04 push ${uniquePart()}`;
    await sink.inbound.text(line.instance, {
        id: `own04-${randomUUID()}`,
        text: marker,
        jid: uniqueJid(),
        pushName: `Push Contact ${uniquePart()}`,
    });
    await expect.poll(() => pushSink.count(ownerEndpoint), { timeout: 20_000 }).toBe(1);
    await memberPage.waitForTimeout(1_500);
    expect(await pushSink.count(ownerEndpoint)).toBe(1);
    expect(await pushSink.count(otherEndpoint)).toBe(0);
    const records = await pushSink.records(ownerEndpoint);
    expect(records).toHaveLength(1);
    const record = records[0];
    expect(record).toBeDefined();
    if (record === undefined) {
        return;
    }
    expect(record.headers["content-encoding"]).toBe("aes128gcm");
    expect(record.headers["content-type"]).toBe("application/octet-stream");
    expect(record.headers["ttl"]).toBe("3600");
    expect(record.headers["authorization"] ?? "").toMatch(/^vapid t=.+, k=/);
    expect(record.bodyLength).toBeGreaterThan(86);
    expect(Buffer.from(record.bodyBase64, "base64").toString("utf8")).not.toContain(marker);
});

test("[OWN-05] another operator and a manager cannot list, read or stream the member personal conversation @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
}) => {
    const current = stack();
    const { org } = await seedOrg("own05");
    const line = await connectLine(current, org, sink, {
        label: "own05",
        ownerActorId: "user:usr_e2e_member",
    });
    const firstOperator = operatorUser(org);
    const operatorToken = await mintActorToken(identity, org, firstOperator);
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const recorder = await startSseRecorder({
        baseUrl: current.baseUrl,
        orgId: org.id,
        token: operatorToken,
    });
    try {
        const marker = `own05 inbound ${uniquePart()}`;
        await sink.inbound.text(line.instance, {
            id: `own05-${randomUUID()}`,
            text: marker,
            jid: uniqueJid(),
            pushName: `Private Contact ${uniquePart()}`,
        });
        const conversation = await waitForConversation(
            current,
            org,
            (item) => item.integration_id === line.integration.id,
            30_000,
            memberToken,
        );
        await recorder.noEvent((event) => event.conversation_id === conversation.id, 1_500);
        const listPage = await current.api.request<{
            items: ConversationRecord[];
            counts: Record<string, number>;
        }>(
            "GET",
            `/admin/v1/orgs/${org.id}/conversations?limit=200`,
            operatorToken,
        );
        expect(listPage.items.some((item) => item.id === conversation.id)).toBe(false);
        expect(listPage.counts.all ?? 0).toBe(0);
        expect(listPage.counts.mine ?? 0).toBe(0);
        expect(listPage.counts.unread ?? 0).toBe(0);
        let readError: unknown = null;
        try {
            await current.api.request(
                "GET",
                `/admin/v1/orgs/${org.id}/conversations/${conversation.id}`,
                operatorToken,
            );
        } catch (error) {
            readError = error;
        }
        expect(readError).toBeInstanceOf(ApiError);
        expect((readError as ApiError).status).toBe(404);
        const operatorContext = await loginAs("operator", firstOperator, {
            org,
            baseUrl: current.baseUrl,
        });
        const operatorPage = await operatorContext.newPage();
        const inbox = new InboxPage(operatorPage, current.baseUrl);
        await inbox.goto(org.id);
        await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
        await expect(inbox.preview(marker)).toHaveCount(0);
        const manager = managerUser(org);
        const managerToken = await mintActorToken(identity, org, manager);
        let managerReadError: unknown = null;
        try {
            await current.api.request(
                "GET",
                `/admin/v1/orgs/${org.id}/conversations/${conversation.id}`,
                managerToken,
            );
        } catch (error) {
            managerReadError = error;
        }
        expect(managerReadError).toBeInstanceOf(ApiError);
        expect((managerReadError as ApiError).status).toBe(404);
        const managerContext = await loginAs("manager", manager, {
            org,
            baseUrl: current.baseUrl,
        });
        const managerPage = await managerContext.newPage();
        const managerInbox = new InboxPage(managerPage, current.baseUrl);
        await managerInbox.goto(org.id);
        await expect(managerInbox.listRegion()).toBeVisible({ timeout: 30_000 });
        await expect(managerInbox.preview(marker)).toHaveCount(0);
    } finally {
        await recorder.stop().catch(() => undefined);
    }
});

test("[OWN-06] owner replies, reacts and closes; customer reopens assigned to the owner without handback @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
}) => {
    const current = stack();
    const { org } = await seedOrg("own06");
    const line = await connectLine(current, org, sink, {
        label: "own06",
        ownerActorId: "user:usr_e2e_member",
    });
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const jid = uniqueJid();
    const marker = `own06 inbound ${uniquePart()}`;
    await sink.inbound.text(line.instance, {
        id: `own06-${randomUUID()}`,
        text: marker,
        jid,
        pushName: `Reopen Contact ${uniquePart()}`,
    });
    const conversationRecord = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === line.integration.id,
        30_000,
        memberToken,
    );
    const memberContext = await loginAs("operator", memberUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const page = await memberContext.newPage();
    const conversation = new WhatsappConversationPage(page, current.baseUrl);
    await conversation.goto(org.id, conversationRecord.id);
    await conversation.expectMessageVisible(marker, 30_000);
    await expect(conversation.handBackToAiButton()).toHaveCount(0);
    await expect(page.getByRole("button", { name: t("conversation.handback"), exact: true })).toHaveCount(0);
    const replyMarker = `own06 reply ${uniquePart()}`;
    await conversation.send(replyMarker);
    await conversation.expectMessageVisible(replyMarker, 30_000);
    await expect
        .poll(
            () =>
                outboundCount(
                    sink,
                    line.instance,
                    (record) => record.kind === "sendText" && (record.text ?? "").includes(replyMarker),
                ),
            { timeout: 30_000 },
        )
        .toBe(1);
    const caption = `own06 file ${uniquePart()}`;
    await conversation.composer().fill(caption);
    await conversation.fileInput().setInputFiles([
        { name: "tiny.pdf", mimeType: "application/pdf", buffer: PDF_BYTES },
    ]);
    await expect(conversation.queueGroup().getByText("tiny.pdf")).toBeVisible({ timeout: 15_000 });
    await conversation.sendButton().click();
    await expect(conversation.messageText("tiny.pdf")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.queueGroup()).toBeHidden({ timeout: 15_000 });
    await expect
        .poll(
            () =>
                outboundCount(
                    sink,
                    line.instance,
                    (record) => record.kind === "sendMedia" && record.fileName === "tiny.pdf",
                ),
            { timeout: 30_000 },
        )
        .toBe(1);
    await conversation.openReactions(marker);
    await conversation.chooseQuickReaction("👍");
    await conversation.expectPill(marker, "👍", 1);
    await expect
        .poll(
            () =>
                outboundCount(
                    sink,
                    line.instance,
                    (record) => record.kind === "sendReaction" && record.reaction === "👍",
                ),
            { timeout: 30_000 },
        )
        .toBe(1);
    await page.waitForTimeout(800);
    expect(
        await outboundCount(
            sink,
            line.instance,
            (record) => record.kind === "sendText" && (record.text ?? "").includes(replyMarker),
        ),
    ).toBe(1);
    expect(
        await outboundCount(
            sink,
            line.instance,
            (record) => record.kind === "sendMedia" && record.fileName === "tiny.pdf",
        ),
    ).toBe(1);
    expect(
        await outboundCount(
            sink,
            line.instance,
            (record) => record.kind === "sendReaction" && record.reaction === "👍",
        ),
    ).toBe(1);
    await page.getByRole("button", { name: t("conversation.moreActions") }).first().click();
    await page.getByRole("menuitem", { name: t("conversation.close"), exact: true }).click();
    const closeDialog = page.getByRole("dialog", {
        name: t("conversation.closeConfirmTitle"),
    });
    await expect(closeDialog).toBeVisible({ timeout: 15_000 });
    await closeDialog.getByRole("button", { name: t("conversation.close"), exact: true }).click();
    await expect
        .poll(
            async () =>
                (await getConversation(current, org, conversationRecord.id, memberToken)).status,
            { timeout: 30_000 },
        )
        .toBe("closed");
    const secondMarker = `own06 reopen ${uniquePart()}`;
    await sink.inbound.text(line.instance, {
        id: `own06-${randomUUID()}`,
        text: secondMarker,
        jid,
        pushName: `Reopen Contact ${uniquePart()}`,
    });
    await expect
        .poll(
            async () => {
                const currentConversation = await getConversation(
                    current,
                    org,
                    conversationRecord.id,
                    memberToken,
                );
                return `${currentConversation.status}|${String(currentConversation.assignee_id)}|${String(currentConversation.agent_id)}`;
            },
            { timeout: 30_000 },
        )
        .toBe("transferred|user:usr_e2e_member|null");
    await conversation.expectMessageVisible(secondMarker, 30_000);
    await expect(conversation.handBackToAiButton()).toHaveCount(0);
});

test("[OWN-07] drawer switches member, assistant and none keeping the same evolution instance @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
}) => {
    const current = stack();
    const { org, department } = await seedOrg("own07");
    const assistant = await seedOwnersAssistant(current, org, department.id, "own07");
    const line = await connectLine(current, org, sink, {
        label: "own07",
        ownerActorId: "user:usr_e2e_member",
    });
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    await sink.inbound.text(line.instance, {
        id: `own07-${randomUUID()}`,
        text: `own07 inbound ${uniquePart()}`,
        jid: uniqueJid(),
        pushName: `Switch Contact ${uniquePart()}`,
    });
    const conversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === line.integration.id,
        30_000,
        memberToken,
    );
    expect(conversation.status).toBe("transferred");
    expect(conversation.assignee_id).toBe("user:usr_e2e_member");
    const managerContext = await loginAs("manager", managerUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const page = await managerContext.newPage();
    const channels = new ChannelsPage(page, current.baseUrl);
    await channels.goto(org.id);
    await expect(channels.whatsappHeading()).toBeVisible({ timeout: 30_000 });
    await channels.openWhatsappDrawer();
    await expect(channels.answeredBySelect()).toHaveValue("member:user:usr_e2e_member");
    const before = await getOrgIntegration(current, org, line.integration.id);
    const beforeVersion = before.version;
    const instanceName = effectiveInstanceName(before);
    const integrationCount = (await listOrgIntegrations(current, org)).length;
    await channels.answeredBySelect().selectOption(`agent:${String(assistant.id)}`);
    await channels.drawerSaveButton().click();
    await expect(channels.changeOwnerDialog()).toBeVisible({ timeout: 15_000 });
    await channels.changeOwnerConfirmButton().click();
    await expect(channels.drawerSavedNotice()).toBeVisible({ timeout: 30_000 });
    let afterAssistant: OrgIntegrationRecord | null = null;
    await expect
        .poll(
            async () => {
                afterAssistant = await getOrgIntegration(current, org, line.integration.id);
                return `${afterAssistant.owner_kind}|${String(afterAssistant.agent_id)}|${String(afterAssistant.owner_actor_id)}|${afterAssistant.connection_state}|${afterAssistant.version}`;
            },
            { timeout: 30_000 },
        )
        .toBe(`agent|${String(assistant.id)}|null|connected|${beforeVersion + 1}`);
    const updatedAssistant = afterAssistant as OrgIntegrationRecord | null;
    if (updatedAssistant !== null) {
        expect(effectiveInstanceName(updatedAssistant)).toBe(instanceName);
        expect(updatedAssistant.id).toBe(line.integration.id);
    }
    await expect(channels.answeredBySelect()).toHaveValue(`agent:${String(assistant.id)}`);
    expect(await channels.whatsappDrawer().getByText(t("whatsapp.autoAnswer")).count()).toBeGreaterThan(0);
    const convAfterAssistant = await getConversation(current, org, conversation.id, memberToken);
    expect(convAfterAssistant.agent_id).toBeNull();
    expect(convAfterAssistant.status).toBe("transferred");
    expect(convAfterAssistant.assignee_id).toBe("user:usr_e2e_member");
    expect(convAfterAssistant.channel_owner_actor_id).toBeNull();
    await channels.answeredBySelect().selectOption("");
    await channels.drawerSaveButton().click();
    await expect(channels.changeOwnerDialog()).toBeVisible({ timeout: 15_000 });
    await channels.changeOwnerConfirmButton().click();
    await expect(channels.drawerSavedNotice()).toBeVisible({ timeout: 30_000 });
    let afterNone: OrgIntegrationRecord | null = null;
    await expect
        .poll(
            async () => {
                afterNone = await getOrgIntegration(current, org, line.integration.id);
                const config = afterNone.configuration ?? {};
                return `${afterNone.owner_kind}|${String(afterNone.agent_id)}|${String(afterNone.owner_actor_id)}|${afterNone.connection_state}|${afterNone.version}|${String(config["department_id"])}`;
            },
            { timeout: 30_000 },
        )
        .toBe(`none|null|null|connected|${beforeVersion + 2}|${String(department.id)}`);
    const updatedNone = afterNone as OrgIntegrationRecord | null;
    if (updatedNone !== null) {
        expect(effectiveInstanceName(updatedNone)).toBe(instanceName);
    }
    await expect(channels.answeredBySelect()).toHaveValue("");
    const convAfterNone = await getConversation(current, org, conversation.id, memberToken);
    expect(convAfterNone.agent_id).toBeNull();
    expect(convAfterNone.status).toBe("transferred");
    expect(convAfterNone.assignee_id).toBe("user:usr_e2e_member");
    await channels.answeredBySelect().selectOption("member:user:usr_e2e_member");
    await channels.drawerSaveButton().click();
    await expect(channels.changeOwnerDialog()).toBeVisible({ timeout: 15_000 });
    await channels.changeOwnerConfirmButton().click();
    await expect(channels.drawerSavedNotice()).toBeVisible({ timeout: 30_000 });
    let afterMember: OrgIntegrationRecord | null = null;
    await expect
        .poll(
            async () => {
                afterMember = await getOrgIntegration(current, org, line.integration.id);
                const config = afterMember.configuration ?? {};
                return `${afterMember.owner_kind}|${String(afterMember.owner_actor_id)}|${String(afterMember.agent_id)}|${afterMember.connection_state}|${afterMember.version}|${String(config["department_id"])}`;
            },
            { timeout: 30_000 },
        )
        .toBe(`member|user:usr_e2e_member|null|connected|${beforeVersion + 3}|undefined`);
    const updatedMember = afterMember as OrgIntegrationRecord | null;
    if (updatedMember !== null) {
        expect(effectiveInstanceName(updatedMember)).toBe(instanceName);
        expect(updatedMember.id).toBe(line.integration.id);
    }
    const convAfterMember = await getConversation(current, org, conversation.id, memberToken);
    expect(convAfterMember.agent_id).toBeNull();
    expect(convAfterMember.status).toBe("transferred");
    expect(convAfterMember.assignee_id).toBe("user:usr_e2e_member");
    expect(convAfterMember.channel_owner_actor_id).toBe("user:usr_e2e_member");
    expect((await listOrgIntegrations(current, org)).length).toBe(integrationCount);
    await channels.whatsappDrawer().getByRole("button", { name: t("whatsapp.close"), exact: true }).first().click();
    await expect(channels.whatsappDrawer()).toBeHidden({ timeout: 15_000 });
    await expect(channels.memberOwnerName("E2E Member")).toBeVisible({ timeout: 30_000 });
    await expect(channels.noOwnerChip()).toHaveCount(0);
});

test("[OWN-08] offboarding the member releases the channel and keeps personal conversations with the previous owner @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    identity,
}) => {
    const current = stack();
    const { org } = await seedOrg("own08");
    const line = await connectLine(current, org, sink, {
        label: "own08",
        ownerActorId: "user:usr_e2e_member",
    });
    await sink.inbound.text(line.instance, {
        id: `own08-${randomUUID()}`,
        text: `own08 inbound ${uniquePart()}`,
        jid: uniqueJid(),
        pushName: `Offboard Contact ${uniquePart()}`,
    });
    const memberToken = await mintActorToken(identity, org, memberUser(org));
    const conversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === line.integration.id,
        30_000,
        memberToken,
    );
    expect(conversation.assignee_id).toBe("user:usr_e2e_member");
    const managerContext = await loginAs("manager", managerUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const page = await managerContext.newPage();
    const channels = new ChannelsPage(page, current.baseUrl);
    await channels.goto(org.id);
    await expect(channels.memberOwnerName("E2E Member")).toBeVisible({ timeout: 30_000 });
    await expect(channels.noOwnerChip()).toHaveCount(0);
    const offboarded = await offboardActor(current, identity, org, memberUser(org), "user:usr_e2e_member");
    expect(offboarded.status, offboarded.text).toBe(200);
    expect(offboarded.body["applied"]).toBe(true);
    const removed = offboarded.body["removed"] as Record<string, unknown>;
    expect(Number(removed["conversation_assignments"] ?? 0)).toBe(0);
    const readIntegration = await getOrgIntegration(current, org, line.integration.id);
    expect(readIntegration.owner_kind).toBe("none");
    expect(readIntegration.owner_actor_id).toBeNull();
    expect(readIntegration.connection_state).toBe("connected");
    await page.reload();
    await expect(channels.whatsappHeading()).toBeVisible({ timeout: 30_000 });
    await expect(channels.noOwnerChip()).toBeVisible({ timeout: 30_000 });
    if (await channels.isMobileLayout()) {
        const manage = channels
            .whatsappCard()
            .getByRole("button", { name: t("channels.manage"), exact: true });
        await expect(manage).toBeVisible({ timeout: 15_000 });
        await manage.click();
        await expect(channels.whatsappDrawer()).toBeVisible({ timeout: 15_000 });
        await expect(channels.answeredBySelect()).toHaveValue("");
    } else {
        await expect(channels.chooseOwnerButton()).toBeVisible({ timeout: 15_000 });
    }
    await expect(channels.memberOwnerName("E2E Member")).toHaveCount(0);
});

test("[OWN-09] team table and mobile cards show edit and the four action menu items @whatsapp-sink @human @matrix", async ({
    loginAs,
}) => {
    const current = stack();
    const { org } = await seedOrg("own09");
    const ownerContext = await loginAs("owner", ownerUser(org), { org, baseUrl: current.baseUrl });
    const page = await ownerContext.newPage();
    const team = new TeamPage(page, current.baseUrl);
    await team.goto(org.id);
    await expect(team.personContainer("member@e2e.invalid")).toBeVisible({ timeout: 30_000 });
    await expect(team.personContainer("owner@e2e.invalid")).toBeVisible({ timeout: 15_000 });
    const mobile = await team.isMobileLayout();
    if (mobile) {
        await expect(page.locator(".poph-co-access-cards")).toBeVisible({ timeout: 15_000 });
        await expect(page.locator(".poph-co-access-card")).toHaveCount(2, { timeout: 15_000 });
    } else {
        await expect(page.locator(".poph-co-dir-table")).toBeVisible({ timeout: 15_000 });
        await expect(page.locator(".poph-co-dir-table tbody tr, .poph-co-dir-table tr")).not.toHaveCount(0);
    }
    await expect(team.editButton("member@e2e.invalid")).toBeVisible({ timeout: 15_000 });
    await expect(team.editButton("member@e2e.invalid")).toHaveText(t("directoryCompany.editRoles"));
    await expect(team.editButton("owner@e2e.invalid")).toBeVisible({ timeout: 15_000 });
    const memberMenu = await team.openActions("member@e2e.invalid", "E2E Member");
    const memberItems = memberMenu.getByRole("menuitem");
    await expect(memberItems).toHaveCount(4);
    await expect(memberItems.nth(0)).toHaveText(t("directoryCompany.editRolesDepartments"));
    await expect(memberItems.nth(1)).toHaveText(t("directoryCompany.channelsAction"));
    await expect(memberItems.nth(2)).toHaveText(t("directoryCompany.connectWhatsappAction"));
    await expect(memberItems.nth(3)).toHaveText(t("directoryCompany.remove"));
    await expect(memberItems.nth(3)).toBeEnabled();
    await team.clickMenuItem(memberMenu, t("directoryCompany.channelsAction"));
    const dialog = team.memberChannelsDialog("E2E Member");
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    await expect(
        dialog.getByText(t("channels.memberChannelsEmptyTitle", { name: "E2E Member" })),
    ).toBeVisible({ timeout: 15_000 });
    await dialog.getByRole("button", { name: t("whatsapp.close"), exact: true }).first().click();
    await expect(dialog).toBeHidden({ timeout: 15_000 });
    const ownerMenu = await team.openActions("owner@e2e.invalid", "E2E Owner");
    const removeLabel = `${t("directoryCompany.remove")} · ${t("directoryCompany.editorSelf")}`;
    const ownerRemove = ownerMenu.getByRole("menuitem", { name: removeLabel, exact: true });
    await expect(ownerRemove).toBeVisible({ timeout: 15_000 });
    await expect(ownerRemove).toBeDisabled();
});

test("[OWN-10] assistant channel turns and handback while assistant-less channel queues without turns @whatsapp-sink @human @matrix", async ({
    loginAs,
    sink,
    llm,
}) => {
    const current = stack();
    const { org, department } = await seedOrg("own10");
    const assistant = await seedOwnersAssistant(current, org, department.id, "own10");
    const assistantName = String(assistant.name);
    const assistantLine = await connectLine(current, org, sink, {
        label: "own10-assistant",
        agentId: String(assistant.id),
    });
    const assistantMarker = `own10 assistant ${uniquePart()}`;
    await sink.inbound.text(assistantLine.instance, {
        id: `own10-a-${randomUUID()}`,
        text: assistantMarker,
        jid: uniqueJid(),
        pushName: `Assistant Contact ${uniquePart()}`,
    });
    const assistantConversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === assistantLine.integration.id,
    );
    await expect
        .poll(
            async () =>
                (await llm.requests()).filter((request) =>
                    JSON.stringify(request.messages).includes(assistantMarker),
                ).length,
            { timeout: 30_000 },
        )
        .toBeGreaterThan(0);
    await expect
        .poll(async () => (await listTurns(current, org, assistantConversation.id)).length, {
            timeout: 30_000,
        })
        .toBeGreaterThan(0);
    await expect
        .poll(
            async () => {
                const messages = await listMessages(current, org, assistantConversation.id);
                return messages.some(
                    (message) => message.direction === "out" && message.origin === "agent",
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await expect
        .poll(
            () => outboundCount(sink, assistantLine.instance, (record) => record.kind === "sendText"),
            { timeout: 30_000 },
        )
        .toBeGreaterThan(0);
    const managerContext = await loginAs("manager", managerUser(org), {
        org,
        baseUrl: current.baseUrl,
    });
    const managerPage = await managerContext.newPage();
    const conversation = new WhatsappConversationPage(managerPage, current.baseUrl);
    await conversation.goto(org.id, assistantConversation.id);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();
    const handbackResponse = managerPage.waitForResponse(
        (response) =>
            response.url().includes(`/conversations/${assistantConversation.id}/handback`) &&
            response.request().method() === "POST",
        { timeout: 30_000 },
    );
    await conversation.handBack();
    const response = await handbackResponse;
    expect(response.status()).toBe(200);
    await expect(conversation.stripAiTitle(assistantName)).toBeVisible({ timeout: 30_000 });
    const assistantLessLine = await connectLine(current, org, sink, {
        label: "own10-less",
        agentId: null,
        departmentId: String(department.id),
    });
    const lessMarker = `own10 less ${uniquePart()}`;
    await sink.inbound.text(assistantLessLine.instance, {
        id: `own10-l-${randomUUID()}`,
        text: lessMarker,
        jid: uniqueJid(),
        pushName: `Queue Contact ${uniquePart()}`,
    });
    const lessConversation = await waitForConversation(
        current,
        org,
        (item) => item.integration_id === assistantLessLine.integration.id,
    );
    expect(lessConversation.status).toBe("transferred");
    expect(lessConversation.assignee_id).toBeNull();
    expect(lessConversation.agent_id).toBeNull();
    expect(lessConversation.target_department_id).toBe(String(department.id));
    expect(await listTurns(current, org, lessConversation.id)).toHaveLength(0);
    await managerPage.waitForTimeout(800);
    expect(
        (await llm.requests()).filter((request) =>
            JSON.stringify(request.messages).includes(lessMarker),
        ),
    ).toHaveLength(0);
    expect((await sink.outbound(assistantLessLine.instance)).length).toBe(0);
    expect(await listTurns(current, org, lessConversation.id)).toHaveLength(0);
});
