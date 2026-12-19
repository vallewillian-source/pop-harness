import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Browser, BrowserContext, Page, TestInfo } from "@playwright/test";
import { expect, test, type ReactivityActorSession } from "../fixtures/reactivity";
import { t } from "../fixtures/i18n";
import { bridgePost, e2eOutDir, readRunJson } from "../fixtures/bridge";
import {
    createReactivityWorld,
    type ReactivityActorData,
    type ReactivityLine,
    type ReactivityWorld,
} from "../harness/reactivity-seed";
import type { SseRecorder } from "../harness/sse-recorder";
import { ReactivityPage } from "../pages/reactivity";
import { formatPhone } from "../../src/i18n/format";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PNG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.png"));
const SLOW_TEXT = "Slow reply arriving in spaced chunks for streaming checks.";

type LooseRecord = Record<string, unknown>;

interface HttpResult {
    status: number;
    body: LooseRecord;
    text: string;
}

function asRecord(value: unknown): LooseRecord {
    return typeof value === "object" && value !== null && !Array.isArray(value)
        ? (value as LooseRecord)
        : {};
}

function textOf(value: unknown): string {
    return typeof value === "string" ? value : "";
}

function requireText(value: string | null | undefined, label: string): string {
    if (typeof value !== "string" || value === "") {
        throw new Error(`missing ${label}`);
    }
    return value;
}

async function httpJson(
    baseUrl: string,
    method: string,
    path: string,
    token: string,
    body?: unknown,
    headers: Record<string, string> = {},
): Promise<HttpResult> {
    const requestHeaders: Record<string, string> = {
        accept: "application/json",
        authorization: `Bearer ${token}`,
        ...headers,
    };
    const init: RequestInit = {
        method,
        headers: requestHeaders,
        signal: AbortSignal.timeout(60_000),
    };
    if (body !== undefined) {
        requestHeaders["content-type"] = "application/json";
        init.body = JSON.stringify(body);
    }
    const response = await fetch(`${baseUrl.replace(/\/+$/, "")}${path}`, init);
    const text = await response.text();
    let parsed: unknown = {};
    if (text !== "") {
        try {
            parsed = JSON.parse(text) as unknown;
        } catch {
            parsed = { raw: text };
        }
    }
    return { status: response.status, body: asRecord(parsed), text };
}

function adminPath(orgId: string, suffix: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}${suffix}`;
}

async function waitConversation(
    world: ReactivityWorld,
    contact: ReturnType<ReactivityWorld["contact"]>,
    line: "w1" | "w2" | "w3",
): Promise<string> {
    let conversationId = "";
    await expect
        .poll(
            async () => {
                const found = await world.findConversation(contact, { line });
                conversationId = found?.id ?? "";
                return conversationId;
            },
            { timeout: 15_000 },
        )
        .not.toBe("");
    return conversationId;
}

async function waitAgentReply(world: ReactivityWorld, conversationId: string): Promise<string> {
    let reply = "";
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("m", conversationId);
                const agent = [...items]
                    .reverse()
                    .find(
                        (message) =>
                            message.direction === "out" &&
                            message.origin === "agent" &&
                            textOf(message.text).trim() !== "",
                    );
                reply = agent === undefined ? "" : textOf(agent.text);
                return reply;
            },
            { timeout: 15_000 },
        )
        .not.toBe("");
    return reply;
}

async function waitMessagesFor(
    world: ReactivityWorld,
    conversationId: string,
    needle: string,
): Promise<void> {
    const deadline = Date.now() + 15_000;
    while (Date.now() < deadline) {
        const items = await world.actions.messages("m", conversationId);
        if (items.some((message) => textOf(message.text).includes(needle))) {
            return;
        }
        await new Promise((resolve) => setTimeout(resolve, 20));
    }
    throw new Error(`timed out waiting for a message containing: ${needle}`);
}

async function openInbox(session: ReactivityActorSession): Promise<void> {
    await session.gotoInbox();
    await expect(session.ui.listRegion()).toBeVisible({ timeout: 30_000 });
}

async function openConversation(
    session: ReactivityActorSession,
    conversationId: string,
): Promise<void> {
    await session.gotoConversation(conversationId);
    await expect(session.ui.header()).toBeVisible({ timeout: 30_000 });
}

function rowLinkIn(session: ReactivityActorSession, section: "queue" | "mine" | "active", name: string) {
    return session.ui
        .section(section)
        .getByRole("link", { name: t("inbox.openConversation", { name }) });
}

async function attachRecorder(
    testInfo: TestInfo,
    name: string,
    recorder: SseRecorder,
): Promise<void> {
    const events = recorder.events.slice(-60).map((event) => ({
        seq: event.seq,
        kind: event.kind,
        conversation_id: event.conversation_id,
        payload: event.payload,
    }));
    await testInfo.attach(name, {
        body: JSON.stringify({ lastEventId: recorder.lastEventId, events }, null, 2),
        contentType: "application/json",
    });
    await recorder.stop().catch(() => undefined);
}

interface CheckOutcome {
    label: string;
    ok: boolean;
    error?: string;
}

function errorLine(error: unknown): string {
    const text = error instanceof Error ? error.message : String(error);
    return text.replace(/\u001b\[[0-9;]*m/g, "").split("\n").slice(0, 4).join(" | ");
}

async function recordCheck(
    outcomes: CheckOutcome[],
    label: string,
    run: () => Promise<unknown>,
): Promise<void> {
    try {
        await run();
        outcomes.push({ label, ok: true });
    } catch (error) {
        outcomes.push({ label, ok: false, error: errorLine(error) });
    }
}

async function assertOutcomes(
    testInfo: TestInfo,
    name: string,
    outcomes: CheckOutcome[],
): Promise<void> {
    await testInfo.attach(name, {
        body: JSON.stringify(outcomes, null, 2),
        contentType: "application/json",
    });
    const failed = outcomes.filter((outcome) => !outcome.ok);
    if (failed.length > 0) {
        throw new Error(
            `failed checks:\n${failed
                .map((outcome) => `- ${outcome.label}: ${outcome.error ?? ""}`)
                .join("\n")}`,
        );
    }
}

function markExpectedFailure(testInfo: TestInfo, issue: string): void {
    test.fail();
    testInfo.annotations.push({ type: "issue", description: issue });
}

function summaryTextOf(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed.startsWith("{")) {
        return trimmed;
    }
    try {
        const parsed = asRecord(JSON.parse(trimmed));
        return textOf(parsed.text).trim();
    } catch {
        return trimmed;
    }
}

async function uploadConversationFile(
    baseUrl: string,
    orgId: string,
    conversationId: string,
    token: string,
    fileName: string,
    caption: string,
): Promise<number> {
    const form = new FormData();
    form.append("client_message_id", randomUUID());
    form.append("caption", caption);
    form.append("file", new Blob([PNG_BYTES], { type: "image/png" }), fileName);
    const response = await fetch(
        `${baseUrl}${adminPath(orgId, `/conversations/${encodeURIComponent(conversationId)}/files`)}`,
        {
            method: "POST",
            headers: { authorization: `Bearer ${token}` },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    await response.text();
    return response.status;
}

async function uploadLibraryFile(
    baseUrl: string,
    orgId: string,
    agentId: string,
    token: string,
    fileName: string,
): Promise<string> {
    const response = await fetch(
        `${baseUrl}${adminPath(
            orgId,
            `/agents/${encodeURIComponent(agentId)}/files?filename=${encodeURIComponent(fileName)}`,
        )}`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${token}`,
                "content-type": "application/octet-stream",
            },
            body: PNG_BYTES,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    if (response.status !== 201) {
        throw new Error(`library upload answered HTTP ${response.status}: ${text}`);
    }
    return requireText(textOf(asRecord(JSON.parse(text)).id), "library file id");
}

async function uploadAgentAvatar(
    baseUrl: string,
    orgId: string,
    agentId: string,
    token: string,
    version: number,
    borderColor: string,
): Promise<HttpResult> {
    const form = new FormData();
    form.append("file", new Blob([PNG_BYTES], { type: "image/png" }), "avatar.png");
    form.append("border_color", borderColor);
    const response = await fetch(
        `${baseUrl}${adminPath(orgId, `/agents/${encodeURIComponent(agentId)}/avatar`)}`,
        {
            method: "PUT",
            headers: {
                authorization: `Bearer ${token}`,
                "if-match": String(version),
            },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    let parsed: unknown = {};
    try {
        parsed = JSON.parse(text) as unknown;
    } catch {
        parsed = { raw: text };
    }
    return { status: response.status, body: asRecord(parsed), text };
}

async function connectOrgLine(
    world: ReactivityWorld,
    token: string,
    input: { instance: string; number: string; departmentId: string },
): Promise<{ id: string; version: number }> {
    const orgId = world.orgs.x.id;
    const created = await httpJson(
        world.baseUrl,
        "POST",
        adminPath(orgId, "/integrations"),
        token,
        {
            kind: "whatsapp",
            agent_id: null,
            config_json: {
                evolution_instance_name: input.instance,
                department_id: input.departmentId,
            },
        },
    );
    if (created.status !== 201) {
        throw new Error(
            `integration create answered HTTP ${created.status}: ${created.text}`,
        );
    }
    const id = requireText(textOf(created.body.id), "integration id");
    const version = typeof created.body.version === "number" ? created.body.version : 1;
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/owner", {
        instance: input.instance,
        number: input.number,
    });
    const qr = await httpJson(
        world.baseUrl,
        "POST",
        adminPath(orgId, `/integrations/${encodeURIComponent(id)}/whatsapp/qrcode`),
        token,
        {},
        { "if-match": String(version) },
    );
    if (qr.status !== 200) {
        throw new Error(`qrcode answered HTTP ${qr.status}: ${qr.text}`);
    }
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/open", { instance: input.instance });
    await expect
        .poll(
            async () => {
                const state = await httpJson(
                    world.baseUrl,
                    "GET",
                    adminPath(
                        orgId,
                        `/integrations/${encodeURIComponent(id)}/whatsapp/state`,
                    ),
                    token,
                );
                return textOf(state.body.connection_state);
            },
            { timeout: 15_000 },
        )
        .toBe("connected");
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/connection", {
        instance: input.instance,
        state: "open",
    });
    await expect
        .poll(
            async () => {
                const item = await httpJson(
                    world.baseUrl,
                    "GET",
                    adminPath(orgId, `/integrations/${encodeURIComponent(id)}`),
                    token,
                );
                return textOf(asRecord(item.body.configuration).phone);
            },
            { timeout: 15_000 },
        )
        .toBe(input.number);
    return { id, version };
}

async function conversationTurns(
    world: ReactivityWorld,
    conversationId: string,
): Promise<LooseRecord[]> {
    const token = world.tokenFor("m");
    const result = await httpJson(
        world.baseUrl,
        "GET",
        adminPath(
            world.orgs.x.id,
            `/conversations/${encodeURIComponent(conversationId)}/turns?limit=50`,
        ),
        token,
    );
    const items = result.body.items;
    return Array.isArray(items) ? items.map((item) => asRecord(item)) : [];
}

interface IsolatedSession {
    context: BrowserContext;
    page: Page;
    ui: ReactivityPage;
}

async function openIsolatedSession(
    browser: Browser,
    baseUrl: string,
    orgId: string,
    actor: ReactivityActorData,
    token: string,
): Promise<IsolatedSession> {
    const context = await browser.newContext({
        viewport: { width: 1440, height: 900 },
        colorScheme: "light",
        locale: "en-US",
    });
    const auth = {
        access_token: token,
        token_type: "Bearer",
        expires_in: 3600,
        user: {
            id: actor.sub,
            email: actor.email,
            display_name: actor.name,
            organizations: actor.memberships.map((membership) => ({
                org_id: membership.tenant,
                name: membership.orgName,
                roles: [...membership.roles],
            })),
        },
    };
    await context.route(/\/v1\/auth\/refresh(?:\?.*)?$/, (route) =>
        route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify(auth),
        }),
    );
    await context.route(/\/v1\/auth\/logout(?:\?.*)?$/, (route) =>
        route.fulfill({ status: 204, body: "" }),
    );
    await context.route(/\/v1\/auth\/switch-org(?:\?.*)?$/, (route) =>
        route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                access_token: token,
                token_type: "Bearer",
                expires_in: 3600,
            }),
        }),
    );
    const page = await context.newPage();
    const ui = new ReactivityPage(page);
    await page.goto(`${baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox`);
    await expect(ui.listRegion()).toBeVisible({ timeout: 30_000 });
    return { context, page, ui };
}

test("[AI-01] inbound to W1 makes the stub assistant reply live in the view and list preview without unread from the outbound message @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const aList = await a.newContext();
    const b = actors.b;
    const recorderA = await a.createRecorder();
    try {
        const contact = world.contact("c1");
        const agentName = requireText(world.integrations.w1.agentName, "w1 agent name");
        const warm = `ai01 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await openInbox(aList);
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        const outcomes: CheckOutcome[] = [];
        const marker = `ai01 live ${world.suffix}`;
        await world.inbound("w1", contact, { text: `E2E:SLOW ${marker}` });
        const reply = SLOW_TEXT;
        await recordCheck(outcomes, "agent bubble appears live in A view", () =>
            expect(a.ui.agentBubbles().filter({ hasText: reply }).last()).toBeVisible({
                timeout: 5_000,
            }),
        );
        await recordCheck(outcomes, "preview shows the assistant author in A list", () =>
            expect(aList.ui.rowAuthor(contact.name)).toContainText(agentName, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "preview shows the reply text in A list", () =>
            expect(aList.ui.rowPreview(contact.name)).toContainText(reply, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "preview shows the assistant author in B list", () =>
            expect(b.ui.rowAuthor(contact.name)).toContainText(agentName, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "preview shows the reply text in B list", () =>
            expect(b.ui.rowPreview(contact.name)).toContainText(reply, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "A list has no unread from the outbound message", () =>
            expect(aList.ui.rowUnread(contact.name)).toHaveCount(0, { timeout: 5_000 }),
        );
        await assertOutcomes(testInfo, "ai01-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
    }
});

test("[AI-02] slow reply streams in the view and shows the list typing chip during the turn @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const b = actors.b;
    const recorderA = await a.createRecorder();
    const recorderB = await b.createRecorder();
    try {
        const contact = world.contact("c1");
        const warm = `ai02 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        const outcomes: CheckOutcome[] = [];
        const marker = `ai02 slow ${world.suffix}`;
        await world.inbound("w1", contact, { text: `E2E:SLOW ${marker}` });
        const streaming = a.ui.streamingIndicator();
        const typing = b.ui.rowTyping(contact.name);
        await recordCheck(outcomes, "view shows the streaming indicator within 3.5 s", () =>
            expect(streaming).toBeVisible({ timeout: 3_500 }),
        );
        await recordCheck(outcomes, "list row shows the typing chip within 3.5 s", () =>
            expect(typing).toBeVisible({ timeout: 3_500 }),
        );
        await waitMessagesFor(world, conversationId, SLOW_TEXT);
        await recordCheck(outcomes, "view streaming indicator is gone after the reply", () =>
            expect(streaming).toHaveCount(0, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "list row typing chip is gone after the reply", () =>
            expect(typing).toHaveCount(0, { timeout: 5_000 }),
        );
        await assertOutcomes(testInfo, "ai02-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
        await attachRecorder(testInfo, "recorder-b", recorderB);
    }
});

test("[AI-03] failed AI turn clears view and list indicators without stuck typing @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const b = actors.b;
    const recorderA = await a.createRecorder();
    const recorderB = await b.createRecorder();
    try {
        const contact = world.contact("c1");
        const warm = `ai03 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        const marker = `ai03 fail ${world.suffix}`;
        await world.inbound("w1", contact, { text: `E2E:FAIL ${marker}` });
        await expect
            .poll(
                async () => {
                    const turns = await conversationTurns(world, conversationId);
                    return turns.some((turn) => textOf(turn.state) === "failed");
                },
                { timeout: 10_000 },
            )
            .toBe(true);
        await expect(a.ui.streamingIndicator()).toHaveCount(0, { timeout: 5_000 });
        await expect(b.ui.rowTyping(contact.name)).toHaveCount(0, { timeout: 5_000 });
        await expect(a.ui.composerForm()).toBeVisible({ timeout: 5_000 });
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
        await attachRecorder(testInfo, "recorder-b", recorderB);
    }
});

test("[AI-04] AI transfer moves the row to the target department queue and updates the open view and panel @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const m = actors.m;
    const recorderA = await a.createRecorder();
    const recorderM = await m.createRecorder();
    try {
        const contact = world.contact("c1");
        const d1 = world.departments.d1;
        const d2 = world.departments.d2;
        const warm = `ai04 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await expect(a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: 5_000 });
        await openInbox(m);
        await expect(m.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        const marker = `ai04 transfer ${world.suffix}`;
        await world.inbound("w1", contact, { text: `E2E:TRANSFER ${marker}` });
        const outcomes: CheckOutcome[] = [];
        let removalSeq = 0;
        await recordCheck(
            outcomes,
            "A recorder receives the removal event for the conversation",
            async () => {
                const removal = await recorderA.waitFor(
                    "conversation.updated",
                    (event) =>
                        event.conversation_id === conversationId &&
                        event.payload.status === "transferred" &&
                        textOf(event.payload.previous_target_department_id) === d1.id,
                    5_000,
                );
                removalSeq = removal.seq;
            },
        );
        await recordCheck(
            outcomes,
            "A recorder receives no message.created for the conversation after removal",
            async () => {
                expect(removalSeq).toBeGreaterThan(0);
                await recorderA.noEvent(
                    (event) =>
                        event.seq > removalSeq &&
                        event.conversation_id === conversationId &&
                        event.kind === "message.created",
                    1_500,
                );
            },
        );
        await recordCheck(outcomes, "A view shows the access-lost state", () =>
            expect(a.ui.accessDenied()).toBeVisible({ timeout: 5_000 }),
        );
        await recordCheck(outcomes, "M row appears in the target department queue", () =>
            expect(rowLinkIn(m, "queue", contact.name)).toBeVisible({ timeout: 5_000 }),
        );
        await recordCheck(outcomes, "M row leaves the active group", () =>
            expect(rowLinkIn(m, "active", contact.name)).toHaveCount(0, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "M queue tab count becomes 1", () =>
            expect(m.ui.scopeTabCount(t("inbox.presetQueueShort"))).toHaveText("1", {
                timeout: 5_000,
            }),
        );
        await recordCheck(outcomes, "M AI tab count becomes 0", () =>
            expect(m.ui.scopeTabCount(t("inbox.presetAiShort"))).toHaveText("0", {
                timeout: 5_000,
            }),
        );
        await recordCheck(outcomes, "M shell D2 department count becomes 1", () =>
            expect(m.ui.shellDepartmentCount(d2.name)).toHaveText("1", { timeout: 5_000 }),
        );
        await assertOutcomes(testInfo, "ai04-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
        await attachRecorder(testInfo, "recorder-m", recorderM);
    }
});

test("[AI-05] agent closes the conversation through the closing tool or flow close path @reactivity", async () => {
    test.skip(
        true,
        "missing helper: the LLM stub exposes no marker for atendimento_encerrar and the E2E harness boots with [flows] active=false, so there is no flow close fixture",
    );
});

test("[AI-06] summary update refreshes the panel context and the list preview fallback live @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const b = actors.b;
    const recorderA = await a.createRecorder();
    const recorderB = await b.createRecorder();
    try {
        const contact = world.contact("c1");
        const agentToken = world.tokenFor("a");
        const first = `E2E:SLOW ai06 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: first });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await expect(a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: 5_000 });
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        for (let index = 2; index <= 16; index += 1) {
            const turnText = `ai06 turn ${index} ${world.suffix}`;
            await world.inbound("w1", contact, { text: turnText });
            await waitMessagesFor(world, conversationId, `Stub reply: ${turnText}`);
        }
        const humanName = `ai06-${world.suffix}.png`;
        const uploaded = await uploadConversationFile(
            world.baseUrl,
            world.orgs.x.id,
            conversationId,
            agentToken,
            humanName,
            "",
        );
        expect(uploaded).toBe(201);
        let summaryText = "";
        await expect
            .poll(
                async () => {
                    const conversation = await world.actions.conversation("m", conversationId);
                    summaryText = summaryTextOf(textOf(conversation.summary));
                    return summaryText;
                },
                { timeout: 15_000 },
            )
            .not.toBe("");
        expect(summaryText).toBe(SLOW_TEXT);
        const outcomes: CheckOutcome[] = [];
        await recordCheck(outcomes, "A panel context summary shows the updated summary", () =>
            expect(a.ui.panelSummary()).toContainText(summaryText, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "B list preview fallback shows the updated summary", () =>
            expect(b.ui.rowPreview(contact.name)).toContainText(summaryText, { timeout: 5_000 }),
        );
        await testInfo.attach("ai06-dom", {
            body: JSON.stringify(
                {
                    summaryText,
                    bPreviewText: (await b.ui.rowPreview(contact.name).innerText()).trim(),
                    aPanelSummaryCount: await a.ui.panelSummary().count(),
                },
                null,
                2,
            ),
            contentType: "application/json",
        });
        await assertOutcomes(testInfo, "ai06-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
        await attachRecorder(testInfo, "recorder-b", recorderB);
    }
});

test("[AI-07] agent file reply appears as an agent bubble with the file and in the panel attachments @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const recorderA = await a.createRecorder();
    try {
        const contact = world.contact("c1");
        const agentId = requireText(world.integrations.w1.agentId, "w1 agent id");
        const fileName = `ai07-${world.suffix}.png`;
        const warm = `ai07 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await expect(
            a.ui.agentBubbles().filter({ hasText: `Stub reply: ${warm}` }),
        ).toBeVisible({ timeout: 5_000 });
        const fileId = await uploadLibraryFile(
            world.baseUrl,
            world.orgs.x.id,
            agentId,
            world.tokenFor("m"),
            fileName,
        );
        const marker = `ai07 file ${world.suffix}`;
        await world.inbound("w1", contact, {
            text: `E2E:SEND_FILE ${fileId} ${marker}`,
        });
        const outcomes: CheckOutcome[] = [];
        await recordCheck(outcomes, "agent bubble shows the sent file name", () =>
            expect(
                a.ui
                    .agentBubbles()
                    .locator(".poph-conv-msg__file-name", { hasText: fileName }),
            ).toBeVisible({ timeout: 8_000 }),
        );
        await recordCheck(outcomes, "panel attachments list the sent file", () =>
            expect(a.ui.panelAttachment(fileName)).toBeVisible({ timeout: 8_000 }),
        );
        const agentReplyText = `Based on the tool result: File queued for sending: ${fileName}`;
        await recordCheck(outcomes, "agent reply text appears as an agent bubble", () =>
            expect(a.ui.agentBubbles().filter({ hasText: agentReplyText })).toBeVisible({
                timeout: 8_000,
            }),
        );
        await testInfo.attach("ai07-dom", {
            body: JSON.stringify(
                {
                    agentBubbles: await a.ui.agentBubbles().count(),
                    fileNamesInAgentBubbles: await a.ui
                        .agentBubbles()
                        .locator(".poph-conv-msg__file-name")
                        .allInnerTexts(),
                    panelAttachments: await a.ui.panelAttachments().count(),
                },
                null,
                2,
            ),
            contentType: "application/json",
        });
        await assertOutcomes(testInfo, "ai07-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-a", recorderA);
    }
});

test("[AI-08] flow node transfers the conversation to the target department @reactivity", async () => {
    test.skip(
        true,
        "missing helper: no flow fixture in the E2E tooling; the harness boots with [flows] active=false",
    );
});

test("[SY-01] auto-close in a dedicated instance closes the conversation and moves the row to Closed @slow @reactivity", async ({
    world,
    isolatedHarness,
    browser,
    identity,
}, testInfo) => {
    void world;
    const previousAutoClose = process.env.POPH_E2E_AUTO_CLOSE;
    process.env.POPH_E2E_AUTO_CLOSE = "1";
    let isolated: Awaited<ReturnType<typeof isolatedHarness>> | null = null;
    const sessions: IsolatedSession[] = [];
    try {
        isolated = await isolatedHarness({});
        if (previousAutoClose === undefined) {
            delete process.env.POPH_E2E_AUTO_CLOSE;
        } else {
            process.env.POPH_E2E_AUTO_CLOSE = previousAutoClose;
        }
        const run = readRunJson(e2eOutDir());
        if (run.bridgeUrl === undefined || run.sink === undefined) {
            throw new Error("the e2e run record has no bridge or evolution sink");
        }
        const isoWorld = await createReactivityWorld({
            baseUrl: isolated.baseUrl,
            globalToken: isolated.globalToken,
            api: isolated.api,
            mint: (user, extra) => identity.mint(user, extra),
            bridgeUrl: run.bridgeUrl,
            sinkUrl: run.sink.url,
        });
        const org = isoWorld.orgs.x;
        const aActor = isoWorld.actors.a;
        const mActor = isoWorld.actors.m;
        const aSession = await openIsolatedSession(
            browser,
            isolated.baseUrl,
            org.id,
            aActor,
            isoWorld.tokenFor(aActor),
        );
        sessions.push(aSession);
        const mSession = await openIsolatedSession(
            browser,
            isolated.baseUrl,
            org.id,
            mActor,
            isoWorld.tokenFor(mActor),
        );
        sessions.push(mSession);
        const contact = isoWorld.contact("c1");
        const marker = `sy01 auto close ${isoWorld.suffix}`;
        await isoWorld.inbound("w1", contact, { text: marker });
        const conversationId = await waitConversation(isoWorld, contact, "w1");
        await aSession.page.goto(
            `${isolated.baseUrl}/orgs/${encodeURIComponent(org.id)}/inbox/${encodeURIComponent(conversationId)}`,
        );
        await expect(aSession.ui.header()).toBeVisible({ timeout: 30_000 });
        await expect(
            aSession.ui.agentBubbles().filter({ hasText: `Stub reply: ${marker}` }),
        ).toBeVisible({ timeout: 15_000 });
        await expect.soft(mSession.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        await expect(aSession.ui.controlStripWithOwner("closed")).toBeVisible({
            timeout: 150_000,
        });
        await expect
            .soft(aSession.ui.composerReopenHint())
            .toBeVisible({ timeout: 5_000 });
        await expect
            .soft(
                aSession.ui
                    .composerForm()
                    .getByRole("button", { name: t("conversation.sendAndReopen") }),
            )
            .toBeVisible({ timeout: 5_000 });
        await expect
            .soft(aSession.ui.panelReopenButton())
            .toBeVisible({ timeout: 5_000 });
        await expect
            .soft(mSession.ui.scopeTabCount(t("inbox.presetClosedShort")))
            .toHaveText("1", { timeout: 5_000 });
        await expect
            .soft(rowLinkIn(mSession as unknown as ReactivityActorSession, "active", contact.name))
            .toHaveCount(0, { timeout: 5_000 });
        await expect
            .soft(mSession.ui.closedTodayLink())
            .toContainText(t("inbox.closedToday", { count: 1 }), { timeout: 5_000 });
        await mSession.ui.tabClosed().click();
        await expect
            .soft(mSession.ui.row(contact.name))
            .toBeVisible({ timeout: 5_000 });
        await expect
            .soft(mSession.ui.rowOwnerBadge(contact.name, "closed"))
            .toBeVisible({ timeout: 5_000 });
        await testInfo.attach("isolated-harness", {
            body: JSON.stringify({
                baseUrl: isolated.baseUrl,
                dataDir: isolated.dataDir,
                logFile: isolated.logFile,
            }),
            contentType: "application/json",
        });
    } finally {
        if (previousAutoClose === undefined) {
            delete process.env.POPH_E2E_AUTO_CLOSE;
        } else {
            process.env.POPH_E2E_AUTO_CLOSE = previousAutoClose;
        }
        for (const session of sessions) {
            await session.context.close().catch(() => undefined);
        }
    }
});

test("[SY-02] inbound reopens an auto-closed conversation live in the list and view @reactivity", async ({
    world,
    actors,
}) => {
    const a = actors.a;
    const m = actors.m;
    const contact = world.contact("c1");
    const agentName = requireText(world.integrations.w1.agentName, "w1 agent name");
    const warm = `sy02 warm ${world.suffix}`;
    await world.inbound("w1", contact, { text: warm });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await openConversation(a, conversationId);
    await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
    await expect(a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: 5_000 });
    await openInbox(m);
    await expect(rowLinkIn(m, "active", contact.name)).toBeVisible({ timeout: 5_000 });
    await a.api.close(conversationId);
    await expect(a.ui.controlStripWithOwner("closed")).toBeVisible({ timeout: 5_000 });
    await expect(a.ui.composerReopenHint()).toBeVisible({ timeout: 5_000 });
    await expect(m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("1", {
        timeout: 5_000,
    });
    await expect(rowLinkIn(m, "active", contact.name)).toHaveCount(0, { timeout: 5_000 });
    const marker = `sy02 reopen ${world.suffix}`;
    await world.inbound("w1", contact, { text: marker });
    await expect.soft(m.ui.scopeTabCount(t("inbox.presetClosedShort"))).toHaveText("0", {
        timeout: 5_000,
    });
    await expect
        .soft(
            m.ui
                .section("active")
                .getByRole("link", { name: t("inbox.openConversation", { name: contact.name }) }),
        )
        .toBeVisible({ timeout: 5_000 });
    await expect.soft(m.ui.rowOwnerBadge(contact.name, "ai")).toBeVisible({ timeout: 5_000 });
    await expect.soft(m.ui.rowPreview(contact.name)).toContainText(marker, { timeout: 5_000 });
    await expect.soft(a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: 5_000 });
    await expect.soft(a.ui.controlStripTitle()).toContainText(agentName, { timeout: 5_000 });
    await expect.soft(a.ui.composerReopenHint()).toHaveCount(0, { timeout: 5_000 });
    await expect.soft(a.ui.composerInput()).toBeEnabled({ timeout: 5_000 });
    await expect
        .soft(a.ui.incomingBubbles().filter({ hasText: marker }))
        .toBeVisible({ timeout: 5_000 });
    await expect.soft(a.ui.panelCloseButton()).toBeVisible({ timeout: 5_000 });
    await expect.soft(a.ui.panelReopenButton()).toHaveCount(0, { timeout: 5_000 });
    await expect.soft(a.ui.panelOwnerValue()).toHaveText(agentName, { timeout: 5_000 });
});

test("[SY-03] assistant avatar change updates the list row owner, header, agent bubbles and panel owner card @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    const a = actors.a;
    const b = actors.b;
    const recorderB = await b.createRecorder();
    try {
        const contact = world.contact("c1");
        const agentId = requireText(world.integrations.w1.agentId, "w1 agent id");
        const warm = `sy03 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await expect(
            a.ui.agentBubbles().filter({ hasText: `Stub reply: ${warm}` }),
        ).toBeVisible({ timeout: 5_000 });
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        const agent = await httpJson(
            world.baseUrl,
            "GET",
            adminPath(world.orgs.x.id, `/agents/${encodeURIComponent(agentId)}`),
            world.tokenFor("m"),
        );
        const version = typeof agent.body.version === "number" ? agent.body.version : 1;
        const uploaded = await uploadAgentAvatar(
            world.baseUrl,
            world.orgs.x.id,
            agentId,
            world.tokenFor("m"),
            version,
            "rose",
        );
        expect(uploaded.status, uploaded.text).toBe(200);
        const outcomes: CheckOutcome[] = [];
        const rowAvatar = b.ui.row(contact.name).locator("img");
        await recordCheck(outcomes, "list row shows the assistant avatar image", () =>
            expect(rowAvatar).not.toHaveCount(0, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "control strip shows the assistant avatar image", () =>
            expect(
                a.ui.conversationRegion().locator(".poph-conv-strip__avatar img"),
            ).toBeVisible({ timeout: 5_000 }),
        );
        await recordCheck(outcomes, "agent bubbles show the assistant avatar image", () =>
            expect(
                a.ui.agentBubbles().locator(".poph-conv-msg__avatar img").last(),
            ).toBeVisible({ timeout: 5_000 }),
        );
        await recordCheck(outcomes, "panel owner card shows the assistant avatar image", () =>
            expect(a.ui.panelOwnerAvatar()).toBeVisible({ timeout: 5_000 }),
        );
        await testInfo.attach("sy03-dom", {
            body: JSON.stringify(
                {
                    rowImages: await b.ui.row(contact.name).locator("img").count(),
                    stripAvatars: await a.ui
                        .conversationRegion()
                        .locator(".poph-conv-strip__avatar img")
                        .count(),
                    bubbleAvatars: await a.ui
                        .agentBubbles()
                        .locator(".poph-conv-msg__avatar img")
                        .count(),
                    panelOwnerAvatars: await a.ui.panelOwnerAvatar().count(),
                },
                null,
                2,
            ),
            contentType: "application/json",
        });
        await assertOutcomes(testInfo, "sy03-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-b", recorderB);
    }
});

test("[SY-04] re-pointing W1 to another assistant updates rows, header and panel owner card live @reactivity", async ({
    world,
    actors,
    api,
    harness,
}) => {
    const a = actors.a;
    const aList = await a.newContext();
    const contact = world.contact("c1");
    const warm = `sy04 warm ${world.suffix}`;
    await world.inbound("w1", contact, { text: warm });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await openConversation(a, conversationId);
    await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
    await openInbox(aList);
    await expect(aList.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    const newName = `G2 Assistant ${world.suffix}`;
    const created = await api.request<{ id: string }>(
        "POST",
        adminPath(world.orgs.x.id, "/agents"),
        harness.globalToken,
        { name: newName, slug: `rcv-g2-${world.suffix}` },
    );
    const newAgentId = requireText(created.id, "second agent id");
    const integrationId = world.integrations.w1.integrationId;
    const detail = await httpJson(
        world.baseUrl,
        "GET",
        adminPath(world.orgs.x.id, `/integrations/${encodeURIComponent(integrationId)}`),
        world.tokenFor("m"),
    );
    const version = typeof detail.body.version === "number" ? detail.body.version : 1;
    const patched = await httpJson(
        world.baseUrl,
        "PATCH",
        adminPath(world.orgs.x.id, `/integrations/${encodeURIComponent(integrationId)}`),
        world.tokenFor("m"),
        { agent_id: newAgentId },
        { "if-match": String(version) },
    );
    expect(patched.status, patched.text).toBe(200);
    await expect.soft(aList.ui.rowAuthor(contact.name)).toContainText(newName, { timeout: 5_000 });
    await expect
        .soft(aList.ui.rowLink(contact.name))
        .toHaveAttribute("aria-description", new RegExp(newName), { timeout: 5_000 });
    await expect.soft(a.ui.controlStripTitle()).toContainText(newName, { timeout: 5_000 });
    await expect.soft(a.ui.panelOwnerValue()).toHaveText(newName, { timeout: 5_000 });
});

test("[SY-05] owner change keeps assigned conversations with A and moves an unassigned one to B with privacy @reactivity", async ({
    world,
    actors,
}) => {
    const a = actors.a;
    const b = actors.b;
    const keptContact = world.contact("c1");
    const movedContact = world.contact("c2");
    const recorderA = await a.createRecorder();
    try {
        await world.inbound("w3", keptContact, { text: `sy05 kept ${world.suffix}` });
        const keptId = await waitConversation(world, keptContact, "w3");
        await world.inbound("w3", movedContact, { text: `sy05 moved ${world.suffix}` });
        const movedId = await waitConversation(world, movedContact, "w3");
        await world.actions.assign("m", movedId, null);
        const keptBefore = await world.actions.conversation("m", keptId);
        expect(keptBefore.assignee_id).toBe(a.actorId);
        const movedBefore = await world.actions.conversation("m", movedId);
        expect(movedBefore.assignee_id).toBeNull();
        await openInbox(a);
        await expect(a.ui.row(keptContact.name)).toBeVisible({ timeout: 5_000 });
        await expect(a.ui.row(movedContact.name)).toBeVisible({ timeout: 5_000 });
        await openInbox(b);
        await b.ui.tabMine().click();
        await expect(b.ui.row(keptContact.name)).toHaveCount(0, { timeout: 5_000 });
        await expect(b.ui.row(movedContact.name)).toHaveCount(0, { timeout: 5_000 });
        const integrationId = world.integrations.w3.integrationId;
        const detail = await httpJson(
            world.baseUrl,
            "GET",
            adminPath(world.orgs.x.id, `/integrations/${encodeURIComponent(integrationId)}`),
            world.tokenFor("m"),
        );
        const version = typeof detail.body.version === "number" ? detail.body.version : 1;
        const patched = await httpJson(
            world.baseUrl,
            "PATCH",
            adminPath(world.orgs.x.id, `/integrations/${encodeURIComponent(integrationId)}`),
            world.tokenFor("m"),
            { owner_actor_id: b.actorId },
            { "if-match": String(version) },
        );
        expect(patched.status, patched.text).toBe(200);
        const removal = await recorderA.waitFor(
            "assignment.changed",
            (event) =>
                event.conversation_id === movedId &&
                event.payload.assignee_id === b.actorId &&
                event.payload.previous_assignee_id === a.actorId,
            5_000,
        );
        const removalUpdated = await recorderA.waitFor(
            "conversation.updated",
            (event) =>
                event.conversation_id === movedId &&
                event.payload.assignee_id === b.actorId &&
                event.payload.previous_assignee_id === a.actorId,
            5_000,
        );
        const quietAfter = Math.max(removal.seq, removalUpdated.seq);
        await expect(a.ui.row(keptContact.name)).toBeVisible({ timeout: 5_000 });
        await expect(a.ui.rowOwnerBadge(keptContact.name, "mine")).toBeVisible({
            timeout: 5_000,
        });
        await expect(a.ui.row(movedContact.name)).toHaveCount(0, { timeout: 5_000 });
        await expect(b.ui.row(movedContact.name)).toBeVisible({ timeout: 5_000 });
        await expect(b.ui.rowOwnerBadge(movedContact.name, "mine")).toBeVisible({
            timeout: 5_000,
        });
        await expect(b.ui.row(keptContact.name)).toHaveCount(0, { timeout: 5_000 });
        const movedText = `sy05 moved live ${world.suffix}`;
        await world.inbound("w3", movedContact, { text: movedText });
        await expect(b.ui.rowPreview(movedContact.name)).toContainText(movedText, {
            timeout: 5_000,
        });
        await recorderA.noEvent(
            (event) => event.seq > quietAfter && event.conversation_id === movedId,
            1_200,
        );
        const visibleAfterRemoval = recorderA.events.filter(
            (event) =>
                event.conversation_id === movedId &&
                event.seq >= removal.seq &&
                event.seq <= quietAfter,
        );
        expect(
            visibleAfterRemoval.every(
                (event) =>
                    event.kind === "conversation.updated" ||
                    event.kind === "assignment.changed",
            ),
            JSON.stringify(visibleAfterRemoval),
        ).toBe(true);
    } finally {
        await recorderA.stop().catch(() => undefined);
    }
});

test("[SY-06] offboarding B while owning a conversation moves it to the D1 queue for A @reactivity", async ({
    world,
    actors,
    identity,
}) => {
    const a = actors.a;
    const m = actors.m;
    const bActor = world.actors.b;
    const contact = world.contact("c1");
    const warm = `sy06 warm ${world.suffix}`;
    await world.inbound("w1", contact, { text: warm });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await m.api.transfer(conversationId, "d1");
    await m.api.assign(conversationId, "b");
    await openInbox(a);
    await openInbox(m);
    await expect(a.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    await expect(m.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    const membership = bActor.memberships.find((item) => item.orgKey === "x");
    if (membership === undefined) {
        throw new Error("actor B has no membership in organization X");
    }
    const serviceToken = await identity.mint(bActor.user, {
        org_id: membership.tenant,
        roles: [],
        scope: ["poph:actor-offboard"],
    });
    const cutoff = new Date(Date.now() - 5_000).toISOString();
    const offboarded = await httpJson(
        world.baseUrl,
        "POST",
        "/v1/internal/actors/offboard",
        serviceToken,
        {
            event_id: `sy06-${randomUUID()}`,
            actor_id: bActor.actorId,
            cutoff,
        },
    );
    expect(offboarded.status, offboarded.text).toBe(200);
    expect(offboarded.body.applied).toBe(true);
    await expect.soft(rowLinkIn(a, "queue", contact.name)).toBeVisible({ timeout: 5_000 });
    await expect.soft(a.ui.rowWait(contact.name)).toBeVisible({ timeout: 5_000 });
    await expect.soft(rowLinkIn(m, "queue", contact.name)).toBeVisible({ timeout: 5_000 });
    await expect
        .soft(a.ui.scopeTabCount(t("inbox.presetQueueShort")))
        .toHaveText("1", { timeout: 5_000 });
    await expect
        .soft(a.ui.shellDepartmentCount(world.departments.d1.name))
        .toHaveText("1", { timeout: 5_000 });
});

test("[SY-07] new department D3 appears in the open panel select and transfer shows it in header and row @reactivity", async ({
    world,
    actors,
    api,
    harness,
}, testInfo) => {
    const m = actors.m;
    const mList = await m.newContext();
    const contact = world.contact("c1");
    const warm = `sy07 warm ${world.suffix}`;
    await world.inbound("w1", contact, { text: warm });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await openConversation(m, conversationId);
    await expect(m.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
    await openInbox(mList);
    await expect(mList.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    const d3Name = `D3 ${world.suffix}`;
    const created = await api.request<{ id: string; name?: string }>(
        "POST",
        adminPath(world.orgs.x.id, "/departments"),
        harness.globalToken,
        { name: d3Name },
    );
    const d3Id = requireText(created.id, "department id");
    const select = m.ui.panelDepartmentSelect();
    await select.focus();
    await expect(select.locator("option").filter({ hasText: d3Name })).toHaveCount(1, {
        timeout: 5_000,
    });
    await select.selectOption(d3Id);
    const outcomes: CheckOutcome[] = [];
    await recordCheck(outcomes, "M view header shows the new department name", () =>
        expect(m.ui.headerTag(d3Name.toUpperCase())).toBeVisible({ timeout: 5_000 }),
    );
    await recordCheck(outcomes, "M list row description shows the new department name", () =>
        expect(mList.ui.rowLink(contact.name)).toHaveAttribute(
            "aria-description",
            new RegExp(d3Name),
            { timeout: 5_000 },
        ),
    );
    await recordCheck(outcomes, "M panel department select keeps the new department", () =>
        expect(m.ui.panelDepartmentSelect()).toHaveValue(d3Id, { timeout: 5_000 }),
    );
    await testInfo.attach("department", {
        body: JSON.stringify({ d3Id, d3Name }),
        contentType: "application/json",
    });
    await assertOutcomes(testInfo, "sy07-checks", outcomes);
});

test("[SY-08] new number W4 connected while the inbox is open shows its via-number badge on inbound @reactivity", async ({
    world,
    actors,
    api,
    harness,
}) => {
    const a = actors.a;
    const contact = world.contact("c3");
    const listLoaded = a.page.waitForResponse(
        (response) =>
            response.request().method() === "GET" &&
            response.url().includes(`/admin/v1/orgs/${world.orgs.x.id}/integrations`) &&
            response.url().includes("limit="),
        { timeout: 30_000 },
    );
    await openInbox(a);
    await listLoaded;
    void api;
    void harness;
    const instance = `rcv-w4-${world.suffix}`;
    const number = "5511999000004";
    const line = await connectOrgLine(world, world.tokenFor("m"), {
        instance,
        number,
        departmentId: world.departments.d1.id,
    });
    const w4Line: ReactivityLine = {
        ...world.integrations.w2,
        integrationId: line.id,
        instance,
        number,
        numberFormatted: formatPhone(number),
    };
    const marker = `sy08 number ${world.suffix}`;
    await world.inbound(w4Line, contact, { text: marker });
    await expect(a.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
    await expect(a.ui.rowPreview(contact.name)).toContainText(marker, { timeout: 5_000 });
    await expect(a.ui.rowViaNumber(contact.name)).toHaveText(
        t("inbox.viaNumber", { phone: formatPhone(number) }),
        { timeout: 5_000 },
    );
});

test("[SY-09] assistant rename updates the row owner name and header agent name live @reactivity", async ({
    world,
    actors,
}, testInfo) => {
    markExpectedFailure(testInfo, "H11");
    const a = actors.a;
    const b = actors.b;
    const recorderB = await b.createRecorder();
    try {
        const contact = world.contact("c1");
        const agentId = requireText(world.integrations.w1.agentId, "w1 agent id");
        const warm = `sy09 warm ${world.suffix}`;
        await world.inbound("w1", contact, { text: warm });
        const conversationId = await waitConversation(world, contact, "w1");
        await waitAgentReply(world, conversationId);
        await openConversation(a, conversationId);
        await expect(a.ui.headerTitle()).toHaveText(contact.name, { timeout: 5_000 });
        await expect(a.ui.controlStripWithOwner("ai")).toBeVisible({ timeout: 5_000 });
        await expect
            .poll(
                async () => {
                    const conversation = await world.actions.conversation("a", conversationId);
                    return typeof conversation.unread === "number" ? conversation.unread : -1;
                },
                { timeout: 5_000 },
            )
            .toBe(0);
        await openInbox(b);
        await expect(b.ui.row(contact.name)).toBeVisible({ timeout: 5_000 });
        await expect(b.ui.rowAuthor(contact.name)).toContainText(
            requireText(world.integrations.w1.agentName, "w1 agent name"),
            { timeout: 5_000 },
        );
        const agent = await httpJson(
            world.baseUrl,
            "GET",
            adminPath(world.orgs.x.id, `/agents/${encodeURIComponent(agentId)}`),
            world.tokenFor("m"),
        );
        const version = typeof agent.body.version === "number" ? agent.body.version : 1;
        const newName = `G Renamed ${world.suffix}`;
        const patched = await httpJson(
            world.baseUrl,
            "PATCH",
            adminPath(world.orgs.x.id, `/agents/${encodeURIComponent(agentId)}`),
            world.tokenFor("m"),
            { name: newName },
            { "if-match": String(version) },
        );
        expect(patched.status, patched.text).toBe(200);
        const outcomes: CheckOutcome[] = [];
        await recordCheck(outcomes, "B list row author shows the renamed assistant", () =>
            expect(b.ui.rowAuthor(contact.name)).toContainText(newName, { timeout: 5_000 }),
        );
        await recordCheck(outcomes, "B list row description shows the renamed assistant", () =>
            expect(b.ui.rowLink(contact.name)).toHaveAttribute(
                "aria-description",
                new RegExp(newName),
                { timeout: 5_000 },
            ),
        );
        await recordCheck(outcomes, "A view control strip shows the renamed assistant", () =>
            expect(a.ui.controlStripTitle()).toContainText(newName, { timeout: 5_000 }),
        );
        await assertOutcomes(testInfo, "sy09-checks", outcomes);
    } finally {
        await attachRecorder(testInfo, "recorder-b", recorderB);
    }
});

test("[SY-10] waiting minutes increase when the browser clock advances with no events @reactivity", async ({
    world,
    actors,
}) => {
    const a = actors.a;
    const contact = world.contact("c1");
    await world.inbound("w1", contact, { text: `sy10 warm ${world.suffix}` });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await actors.m.api.transfer(conversationId, "d1");
    await a.page.clock.install();
    await openInbox(a);
    await expect(a.ui.row(contact.name)).toBeVisible({ timeout: 10_000 });
    const wait = a.ui.rowWait(contact.name);
    await expect(wait).toBeVisible({ timeout: 5_000 });
    const before = (await wait.innerText()).trim();
    await a.page.clock.fastForward(180_000);
    await expect
        .poll(async () => (await wait.innerText()).trim(), { timeout: 5_000 })
        .not.toBe(before);
    const after = (await wait.innerText()).trim();
    const beforeMinutes = Number.parseInt(before.replace(/[^0-9]/g, ""), 10);
    const afterMinutes = Number.parseInt(after.replace(/[^0-9]/g, ""), 10);
    expect(afterMinutes).toBeGreaterThan(beforeMinutes);
    expect(after).toMatch(/^\d+ min$/);
});

test("[SY-11] relative time changes when the browser clock advances after a new message @reactivity", async ({
    world,
    actors,
}) => {
    const a = actors.a;
    const contact = world.contact("c1");
    await a.page.clock.install();
    await openInbox(a);
    const marker = `sy11 message ${world.suffix}`;
    await world.inbound("w1", contact, { text: marker });
    const conversationId = await waitConversation(world, contact, "w1");
    await waitAgentReply(world, conversationId);
    await expect(a.ui.row(contact.name)).toBeVisible({ timeout: 10_000 });
    await expect(a.ui.rowPreview(contact.name)).toContainText(marker, { timeout: 5_000 });
    const time = a.ui.rowTime(contact.name);
    await expect(time).toHaveText(t("inbox.relativeNow"), { timeout: 5_000 });
    await a.page.clock.fastForward(120_000);
    await expect
        .poll(async () => (await time.innerText()).trim(), { timeout: 5_000 })
        .not.toBe(t("inbox.relativeNow"));
    const after = (await time.innerText()).trim();
    expect(after).toMatch(/^\d+ min$/);
});
