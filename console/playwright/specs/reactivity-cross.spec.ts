import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type {
    ConsoleMessage,
    Frame,
    Locator,
    Page,
    Request,
} from "@playwright/test";
import { bridgePost } from "../fixtures/bridge";
import { t } from "../fixtures/i18n";
import { expect, test, type ReactivityActorSession } from "../fixtures/reactivity";
import type {
    ContactRef,
    InboundPayload,
    LineRef,
    OrgKey,
    ReactivityWorld,
} from "../harness/reactivity-seed";
import { ReactivityPage } from "../pages/reactivity";

const TIMEOUT = 5_000;
const READY_TIMEOUT = 30_000;
const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PNG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.png"));

interface HarnessInfo {
    baseUrl: string;
    globalToken: string;
}

function sleep(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

function inboxUrl(world: ReactivityWorld, orgKey: OrgKey = "x"): string {
    return `${world.baseUrl}/orgs/${encodeURIComponent(world.orgs[orgKey].id)}/inbox`;
}

function conversationUrl(world: ReactivityWorld, conversationId: string, orgKey: OrgKey = "x"): string {
    return `${inboxUrl(world, orgKey)}/${encodeURIComponent(conversationId)}`;
}

function internalUrl(world: ReactivityWorld, conversationId?: string, orgKey: OrgKey = "x"): string {
    const base = `${inboxUrl(world, orgKey)}/internal`;
    return conversationId === undefined ? base : `${base}/${encodeURIComponent(conversationId)}`;
}

function orgApiPath(world: ReactivityWorld, orgKey: OrgKey, suffix: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(world.orgs[orgKey].id)}${suffix}`;
}

async function waitListReady(ui: ReactivityPage): Promise<void> {
    await expect(ui.listRegion()).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.loadingSkeleton()).toBeHidden({ timeout: READY_TIMEOUT });
}

async function waitConversationReady(ui: ReactivityPage): Promise<void> {
    await expect(ui.conversationRegion()).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.headerTitle()).toBeVisible({ timeout: READY_TIMEOUT });
}

async function findConversationSoon(
    world: ReactivityWorld,
    contact: ContactRef,
    line: LineRef,
): Promise<{ id: string }> {
    const deadline = Date.now() + READY_TIMEOUT;
    let lastError = "";
    while (Date.now() < deadline) {
        try {
            const found = await world.findConversation(contact, { line });
            if (found !== null) {
                return found;
            }
        } catch (error) {
            lastError = error instanceof Error ? error.message : String(error);
        }
        await sleep(100);
    }
    throw new Error(`conversation not found for ${String(contact)}${lastError === "" ? "" : `: ${lastError}`}`);
}

async function inboundConversation(
    world: ReactivityWorld,
    line: LineRef,
    contact: ContactRef,
    input: InboundPayload,
): Promise<{ id: string }> {
    await world.inbound(line, contact, input);
    const conversation = await findConversationSoon(world, contact, line);
    if (input.reaction === undefined) {
        const wantedText = input.text;
        if (typeof wantedText === "string" && wantedText !== "") {
            await expect
                .poll(
                    async () => {
                        const messages = await world.actions.messages(world.actors.m, conversation.id);
                        return messages.some((message) => message.text === wantedText);
                    },
                    { timeout: 20_000 },
                )
                .toBe(true);
        } else {
            await expect
                .poll(
                    async () => (await world.actions.messages(world.actors.m, conversation.id)).length,
                    { timeout: 20_000 },
                )
                .toBeGreaterThan(0);
        }
    }
    return conversation;
}

interface PendingRequestEntry {
    url: string;
    started: number;
}

interface ApiDurationEntry {
    url: string;
    ms: number;
}

interface PageWatch {
    eventRequests: string[];
    listFetches: number[];
    apiDurations: ApiDurationEntry[];
    pending: Map<Request, PendingRequestEntry>;
    consoleErrors: string[];
    pageErrors: string[];
    navigationCount: () => number;
    stop: () => void;
}

function watchPage(page: Page): PageWatch {
    const eventRequests: string[] = [];
    const listFetches: number[] = [];
    const apiDurations: ApiDurationEntry[] = [];
    const pending = new Map<Request, PendingRequestEntry>();
    const consoleErrors: string[] = [];
    const pageErrors: string[] = [];
    let navigations = 0;
    const isEvents = (url: string) => /\/admin\/v1\/orgs\/[^/]+\/events(?:\?|$)/.test(url);
    const onRequest = (request: Request): void => {
        const url = request.url();
        if (!url.includes("/admin/v1/")) return;
        if (isEvents(url)) {
            eventRequests.push(url);
            return;
        }
        pending.set(request, { url, started: Date.now() });
        if (url.includes("/conversations?") && url.includes("limit=40")) {
            listFetches.push(Date.now());
        }
    };
    const onFinished = (request: Request): void => {
        const entry = pending.get(request);
        if (entry === undefined) return;
        pending.delete(request);
        apiDurations.push({ url: entry.url, ms: Date.now() - entry.started });
    };
    const onConsole = (message: ConsoleMessage): void => {
        if (message.type() !== "error") return;
        const url = message.location().url;
        if (url.includes("/manifests/") && message.text().includes("status of 404")) return;
        consoleErrors.push(`${message.text()} @ ${url}`);
    };
    const onPageError = (error: Error): void => {
        pageErrors.push(error.message);
    };
    const onNavigated = (frame: Frame): void => {
        if (frame === page.mainFrame()) navigations += 1;
    };
    page.on("request", onRequest);
    page.on("requestfinished", onFinished);
    page.on("requestfailed", onFinished);
    page.on("console", onConsole);
    page.on("pageerror", onPageError);
    page.on("framenavigated", onNavigated);
    return {
        eventRequests,
        listFetches,
        apiDurations,
        pending,
        consoleErrors,
        pageErrors,
        navigationCount: () => navigations,
        stop: () => {
            page.off("request", onRequest);
            page.off("requestfinished", onFinished);
            page.off("requestfailed", onFinished);
            page.off("console", onConsole);
            page.off("pageerror", onPageError);
            page.off("framenavigated", onNavigated);
        },
    };
}

function expectCleanConsole(watch: PageWatch): void {
    expect(watch.pageErrors, "pageerror").toEqual([]);
    expect(watch.consoleErrors, "console.error").toEqual([]);
}

function pendingOlderThan(watch: PageWatch, maxAgeMs: number, filter?: (url: string) => boolean): string[] {
    const now = Date.now();
    const entries: string[] = [];
    for (const entry of watch.pending.values()) {
        if (filter !== undefined && !filter(entry.url)) continue;
        if (now - entry.started > maxAgeMs) entries.push(entry.url);
    }
    return entries;
}

function eventsRequestOf(page: Page, world: ReactivityWorld, orgKey: OrgKey = "x"): Promise<Request> {
    const segment = orgApiPath(world, orgKey, "/events");
    return page.waitForRequest(
        (request) => request.method() === "GET" && request.url().includes(segment),
        { timeout: READY_TIMEOUT },
    );
}

async function streamHeadersOf(request: Request): Promise<Record<string, string>> {
    const raw = await request.allHeaders();
    const headers: Record<string, string> = { accept: "text/event-stream" };
    if (raw.authorization !== undefined) headers.authorization = raw.authorization;
    if (raw["last-event-id"] !== undefined) headers["last-event-id"] = raw["last-event-id"];
    return headers;
}

function frameSeq(frame: string): number | null {
    for (const line of frame.split("\n")) {
        if (!line.startsWith("data:")) continue;
        const raw = line.slice(5).trim();
        try {
            const parsed = JSON.parse(raw) as { seq?: unknown };
            if (typeof parsed.seq === "number" && Number.isFinite(parsed.seq)) {
                return parsed.seq;
            }
        } catch {
            return null;
        }
    }
    return null;
}

async function readStreamSeqs(
    url: string,
    headers: Record<string, string>,
    windowMs: number,
): Promise<number[]> {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), windowMs);
    const seqs: number[] = [];
    try {
        const response = await fetch(url, { method: "GET", headers, signal: controller.signal });
        if (!response.ok) {
            throw new Error(`stream tap answered HTTP ${response.status}`);
        }
        const body = response.body;
        if (body === null) return seqs;
        const reader = body.getReader();
        const decoder = new TextDecoder();
        let pending = "";
        for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            if (value !== undefined) {
                pending += decoder.decode(value, { stream: true }).replace(/\r\n?/g, "\n");
            }
            let boundary = pending.indexOf("\n\n");
            while (boundary !== -1) {
                const frame = pending.slice(0, boundary);
                pending = pending.slice(boundary + 2);
                const seq = frameSeq(frame);
                if (seq !== null) seqs.push(seq);
                boundary = pending.indexOf("\n\n");
            }
        }
    } catch (error) {
        if (!(error instanceof DOMException && error.name === "AbortError")) {
            throw error;
        }
    } finally {
        clearTimeout(timer);
        controller.abort();
    }
    return seqs;
}

async function jsonRequest<T>(
    url: string,
    token: string,
    method = "GET",
    body?: unknown,
    extraHeaders: Record<string, string> = {},
): Promise<T> {
    const headers: Record<string, string> = {
        accept: "application/json",
        authorization: `Bearer ${token}`,
        ...extraHeaders,
    };
    const init: RequestInit = {
        method,
        headers,
        signal: AbortSignal.timeout(30_000),
    };
    if (body !== undefined) {
        headers["content-type"] = "application/json";
        init.body = JSON.stringify(body);
    }
    const response = await fetch(url, init);
    const text = await response.text();
    if (!response.ok) {
        throw new Error(
            `${method} ${url} answered HTTP ${response.status}: ${text.slice(0, 300)}`,
        );
    }
    return (text === "" ? null : JSON.parse(text)) as T;
}

async function connectOwnerLine(
    harness: HarnessInfo,
    world: ReactivityWorld,
    orgKey: OrgKey,
    instance: string,
    number: string,
    ownerActorId: string,
): Promise<void> {
    const base = harness.baseUrl;
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/owner", { instance, number });
    const created = await jsonRequest<{ id: string; version?: number }>(
        `${base}${orgApiPath(world, orgKey, "/integrations")}`,
        harness.globalToken,
        "POST",
        {
            kind: "whatsapp",
            agent_id: null,
            owner_actor_id: ownerActorId,
            config_json: { evolution_instance_name: instance },
        },
    );
    const version = typeof created.version === "number" ? created.version : 1;
    const integrationPath = orgApiPath(world, orgKey, `/integrations/${encodeURIComponent(created.id)}`);
    await jsonRequest(
        `${base}${integrationPath}/whatsapp/qrcode`,
        harness.globalToken,
        "POST",
        {},
        { "if-match": String(version) },
    );
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/open", { instance });
    await expect
        .poll(
            async () => {
                const state = await jsonRequest<{ connection_state?: string }>(
                    `${base}${integrationPath}/whatsapp/state`,
                    harness.globalToken,
                );
                return state.connection_state;
            },
            { timeout: 30_000 },
        )
        .toBe("connected");
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/connection", { instance, state: "open" });
    await expect
        .poll(
            async () => {
                const item = await jsonRequest<{ configuration?: { phone?: string } }>(
                    `${base}${integrationPath}`,
                    harness.globalToken,
                );
                return item.configuration?.phone;
            },
            { timeout: 15_000 },
        )
        .toBe(number);
}

async function sendLineInbound(
    world: ReactivityWorld,
    instance: string,
    contact: ContactRef,
    id: string,
    text: string,
): Promise<void> {
    const resolved = world.contact(contact);
    await bridgePost(world.bridgeUrl, "/__e2e/bridge/sink/inbound/text", {
        instance,
        options: {
            id,
            jid: resolved.jid,
            fromMe: false,
            pushName: resolved.name,
            text,
        },
    });
}

function tabCountValue(text: string | null): number {
    const match = /(\d+)\s*$/.exec((text ?? "").trim());
    return match === null ? 0 : Number.parseInt(match[1] ?? "0", 10);
}

async function tabCount(ui: ReactivityPage, shortLabel: string): Promise<number> {
    return tabCountValue(await ui.scopeTabCount(shortLabel).textContent());
}

async function readShellInboxCount(ui: ReactivityPage): Promise<number> {
    if ((await ui.shellInboxCount().count()) === 0) return 0;
    return tabCountValue(await ui.shellInboxCount().first().textContent());
}

async function readDepartmentCount(ui: ReactivityPage, name: string): Promise<number> {
    if ((await ui.shellDepartmentItem(name).count()) === 0) return 0;
    if ((await ui.shellDepartmentCount(name).count()) === 0) return 0;
    return tabCountValue(await ui.shellDepartmentCount(name).first().textContent());
}

function parseTitleCount(title: string): number {
    const match = /^\((\d+)\)\s/.exec(title.trim());
    return match === null ? 0 : Number.parseInt(match[1] ?? "0", 10);
}

interface DepartmentCounter {
    open: number;
    unread: number;
    waiting: number;
}

async function departmentCounters(
    world: ReactivityWorld,
    session: ReactivityActorSession,
    orgKey: OrgKey = "x",
): Promise<Map<string, DepartmentCounter>> {
    const response = await jsonRequest<{
        departments: Array<{ department_id: string; open: number; unread: number; waiting: number }>;
    }>(
        `${world.baseUrl}${orgApiPath(world, orgKey, "/conversations/department-counts")}`,
        session.token,
    );
    const map = new Map<string, DepartmentCounter>();
    for (const item of response.departments) {
        map.set(item.department_id, {
            open: item.open,
            unread: item.unread,
            waiting: item.waiting,
        });
    }
    return map;
}

function expectedDepartmentChip(counter: DepartmentCounter | undefined): number {
    if (counter === undefined) return 0;
    if (counter.waiting > 0) return counter.waiting;
    if (counter.unread > 0) return counter.unread;
    return 0;
}

async function counterMismatches(world: ReactivityWorld, session: ReactivityActorSession): Promise<string[]> {
    const mismatches: string[] = [];
    const page = session.page;
    const ui = session.ui;
    const server = await session.api.conversations({ limit: 1 });
    const rawCounts = server.counts ?? {};
    const counts = {
        all: rawCounts.all ?? 0,
        queue: rawCounts.queue ?? 0,
        mine: rawCounts.mine ?? 0,
        ai: rawCounts.ai ?? 0,
        unread: rawCounts.unread ?? 0,
        closed: rawCounts.closed ?? 0,
    };
    const tabSpecs: Array<{ key: string; short: string; server: number }> = [
        { key: "all", short: t("inbox.presetAllShort"), server: counts.all },
        { key: "queue", short: t("inbox.presetQueueShort"), server: counts.queue },
        { key: "mine", short: t("inbox.presetMineShort"), server: counts.mine },
        { key: "ai", short: t("inbox.presetAiShort"), server: counts.ai },
        { key: "closed", short: t("inbox.presetClosedShort"), server: counts.closed },
    ];
    for (const spec of tabSpecs) {
        if ((await ui.scopeTab(spec.short).count()) === 0) continue;
        const actual = await tabCount(ui, spec.short);
        if (actual !== spec.server) {
            mismatches.push(`tab ${spec.key}: ui=${actual} server=${spec.server}`);
        }
    }
    const deptCounters = await departmentCounters(world, session);
    for (const key of ["d1", "d2"] as const) {
        const department = world.departments[key];
        const serverChip = expectedDepartmentChip(deptCounters.get(department.id));
        const uiChip = await readDepartmentCount(ui, department.name);
        if (uiChip !== serverChip) {
            mismatches.push(`department ${key}: ui=${uiChip} server=${serverChip}`);
        }
    }
    const shellUi = await readShellInboxCount(ui);
    if (shellUi !== counts.unread) {
        mismatches.push(`shell inbox: ui=${shellUi} server=${counts.unread}`);
    }
    const mineUnread = await session.api.conversations({ assignee: "me", unread: true, limit: 100 });
    const titleUi = parseTitleCount(await page.title());
    if (titleUi !== mineUnread.items.length) {
        mismatches.push(`title unread: ui=${titleUi} server=${mineUnread.items.length}`);
    }
    return mismatches;
}

async function waitCountersMatch(
    world: ReactivityWorld,
    sessions: Record<string, ReactivityActorSession>,
): Promise<Record<string, string[]>> {
    let last: Record<string, string[]> = {};
    const deadline = Date.now() + TIMEOUT;
    for (;;) {
        last = {};
        let clean = true;
        for (const [key, session] of Object.entries(sessions)) {
            const mismatches = await counterMismatches(world, session);
            if (mismatches.length > 0) clean = false;
            last[key] = mismatches;
        }
        if (clean) return last;
        if (Date.now() >= deadline) return last;
        await sleep(200);
    }
}

async function hideDocument(page: Page): Promise<void> {
    await page.evaluate(() => {
        Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
        Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
        document.dispatchEvent(new Event("visibilitychange"));
    });
}

async function showDocument(page: Page): Promise<void> {
    await page.evaluate(() => {
        Object.defineProperty(document, "hidden", { configurable: true, get: () => false });
        Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "visible" });
        document.dispatchEvent(new Event("visibilitychange"));
    });
}

function rowNames(ui: ReactivityPage): Locator {
    return ui.rows().locator(".poph-conv-item__name");
}

async function applyDepartmentAndStatus(
    ui: ReactivityPage,
    departmentId: string,
    status: string,
): Promise<void> {
    const page = ui.page;
    await ui.listFiltersButton().click();
    const panel = page.getByRole("dialog", { name: t("inbox.filters") });
    await expect(panel).toBeVisible({ timeout: 15_000 });
    await panel.getByLabel(t("inbox.filterDepartment")).selectOption({ value: departmentId });
    const filtered = page.waitForResponse(
        (response) => {
            if (response.request().method() !== "GET") return false;
            const url = response.url();
            return (
                url.includes("/conversations?") &&
                url.includes(`department=${encodeURIComponent(departmentId)}`) &&
                url.includes(`status=${status}`)
            );
        },
        { timeout: READY_TIMEOUT },
    );
    await panel.getByLabel(t("inbox.filterStatus")).selectOption({ value: status });
    await filtered;
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden({ timeout: 15_000 });
    await waitListReady(ui);
}

async function waitListQuery(page: Page, predicate: (url: string) => boolean): Promise<void> {
    await page.waitForResponse(
        (response) =>
            response.request().method() === "GET" &&
            response.url().includes("/conversations?") &&
            predicate(response.url()),
        { timeout: READY_TIMEOUT },
    );
}

test("[XS-01] two tabs in one context keep one event stream per tab and update live @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const conversation = await inboundConversation(world, "w2", contact, {
        text: `xs01 seed ${world.suffix}`,
        id: `xs01-seed-${world.suffix}`,
    });
    const inboxPage = actors.a.page;
    const inboxUi = actors.a.ui;
    const inboxWatch = watchPage(inboxPage);
    const inboxReady = eventsRequestOf(inboxPage, world);
    await inboxPage.goto(inboxUrl(world));
    const inboxEvents = await inboxReady;
    await waitListReady(inboxUi);
    const conversationPage = await actors.a.context.newPage();
    const conversationUi = new ReactivityPage(conversationPage);
    const conversationWatch = watchPage(conversationPage);
    const conversationReady = eventsRequestOf(conversationPage, world);
    await conversationPage.goto(conversationUrl(world, conversation.id));
    const conversationEvents = await conversationReady;
    await waitConversationReady(conversationUi);
    await waitListReady(conversationUi);
    expect(inboxEvents.url()).toContain(orgApiPath(world, "x", "/events"));
    expect(conversationEvents.url()).toContain(orgApiPath(world, "x", "/events"));
    await expect.poll(() => inboxWatch.eventRequests.length, { timeout: TIMEOUT }).toBe(1);
    await expect.poll(() => conversationWatch.eventRequests.length, { timeout: TIMEOUT }).toBe(1);
    const text = `xs01 live ${world.suffix}`;
    await world.inbound("w2", contact, { text, id: `xs01-live-${world.suffix}` });
    await expect(inboxUi.rowPreview(contact.name)).toContainText(text, { timeout: TIMEOUT });
    await expect(conversationUi.rowPreview(contact.name)).toContainText(text, { timeout: TIMEOUT });
    await expect(conversationUi.bubbleText(text)).toBeVisible({ timeout: TIMEOUT });
    await expect(conversationUi.messageItem(text)).toHaveCount(1, { timeout: TIMEOUT });
    expect(inboxWatch.eventRequests.length).toBeLessThanOrEqual(1);
    expect(conversationWatch.eventRequests.length).toBeLessThanOrEqual(1);
    expect(pendingOlderThan(inboxWatch, TIMEOUT)).toEqual([]);
    expect(pendingOlderThan(conversationWatch, TIMEOUT)).toEqual([]);
    expect(inboxWatch.apiDurations.filter((entry) => entry.ms > TIMEOUT)).toEqual([]);
    expect(conversationWatch.apiDurations.filter((entry) => entry.ms > TIMEOUT)).toEqual([]);
    expectCleanConsole(inboxWatch);
    expectCleanConsole(conversationWatch);
    inboxWatch.stop();
    conversationWatch.stop();
});

test("[XS-02] three tabs in one context stay live and API calls complete under 2 s @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const conversation = await inboundConversation(world, "w2", contact, {
        text: `xs02 seed ${world.suffix}`,
        id: `xs02-seed-${world.suffix}`,
    });
    const internalConversation = await world.actions.internalCreate(
        world.actors.a,
        [world.actors.b],
    );
    const inboxPage = await actors.a.context.newPage();
    const conversationPage = await actors.a.context.newPage();
    const internalPage = await actors.a.context.newPage();
    const inboxUi = new ReactivityPage(inboxPage);
    const conversationUi = new ReactivityPage(conversationPage);
    const internalUi = new ReactivityPage(internalPage);
    const inboxWatch = watchPage(inboxPage);
    const conversationWatch = watchPage(conversationPage);
    const internalWatch = watchPage(internalPage);
    const inboxReady = eventsRequestOf(inboxPage, world);
    await inboxPage.goto(inboxUrl(world));
    await inboxReady;
    await waitListReady(inboxUi);
    const conversationReady = eventsRequestOf(conversationPage, world);
    await conversationPage.goto(conversationUrl(world, conversation.id));
    await conversationReady;
    await waitConversationReady(conversationUi);
    const internalReady = eventsRequestOf(internalPage, world);
    await internalPage.goto(internalUrl(world, internalConversation.id));
    await internalReady;
    await expect(internalUi.internalThread()).toBeVisible({ timeout: READY_TIMEOUT });
    for (const watch of [inboxWatch, conversationWatch, internalWatch]) {
        await expect.poll(() => watch.eventRequests.length, { timeout: TIMEOUT }).toBe(1);
    }
    const navigationBefore = [
        inboxWatch.navigationCount(),
        conversationWatch.navigationCount(),
        internalWatch.navigationCount(),
    ];
    const text = `xs02 external ${world.suffix}`;
    const internalText = `xs02 internal ${world.suffix}`;
    await world.inbound("w2", contact, { text, id: `xs02-live-${world.suffix}` });
    await world.actions.internalPost(world.actors.b, internalConversation.id, internalText);
    await expect(inboxUi.rowPreview(contact.name)).toContainText(text, { timeout: TIMEOUT });
    await expect(conversationUi.bubbleText(text)).toBeVisible({ timeout: TIMEOUT });
    await expect(internalUi.internalMessageItem(internalText)).toBeVisible({ timeout: TIMEOUT });
    expect([
        inboxWatch.navigationCount(),
        conversationWatch.navigationCount(),
        internalWatch.navigationCount(),
    ]).toEqual(navigationBefore);
    const target = (url: string): boolean => /\/(?:conversations|messages)(?:\/|$|\?)/.test(new URL(url).pathname);
    const watches = [inboxWatch, conversationWatch, internalWatch];
    const durations = watches.flatMap((watch) => watch.apiDurations).filter((entry) => target(entry.url));
    expect(durations.length).toBeGreaterThan(0);
    expect(durations.filter((entry) => entry.ms >= 2_000)).toEqual([]);
    expect(watches.flatMap((watch) => pendingOlderThan(watch, 2_000, target))).toEqual([]);
    for (const watch of watches) {
        expect(watch.eventRequests.length).toBeLessThanOrEqual(1);
        watch.stop();
    }
});

test("[XS-03] a fresh inbox does not replay old events, refetch twice or inflate unread badges @reactivity", async ({
    world,
    actors,
}) => {
    test.info().annotations.push({ type: "issue", description: "H4" });
    test.fail();
    const contact = world.contact("c1");
    const session = actors.a;
    const seeder = await session.createRecorder();
    let sent = 1;
    const firstText = `xs03 history 1 ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText, id: `xs03-${world.suffix}-1` });
    const conversation = await findConversationSoon(world, contact, "w2");
    const latestMatches = async (text: string): Promise<boolean> => {
        const latest = await world.actions.latestMessage(session, conversation.id);
        return latest?.text === text;
    };
    while ((seeder.lastEventId ?? 0) < 310 && sent < 185) {
        const batchEnd = sent + 8;
        for (let index = sent + 1; index <= batchEnd; index += 1) {
            await world.inbound("w2", contact, {
                text: `xs03 history ${index} ${world.suffix}`,
                id: `xs03-${world.suffix}-${index}`,
            });
        }
        sent = batchEnd;
        await expect
            .poll(() => latestMatches(`xs03 history ${sent} ${world.suffix}`), {
                timeout: 20_000,
            })
            .toBe(true);
        await expect
            .poll(() => seeder.lastEventId ?? 0, { timeout: 20_000 })
            .toBeGreaterThanOrEqual(sent);
    }
    let head = seeder.lastEventId ?? 0;
    for (let attempt = 0; attempt < 10; attempt += 1) {
        await sleep(300);
        const now = seeder.lastEventId ?? 0;
        if (now === head && attempt >= 2) break;
        head = now;
    }
    expect(head).toBeGreaterThanOrEqual(300);
    await seeder.stop();
    const serverPage = await session.api.conversations({ limit: 200 });
    const serverUnreadConversations = serverPage.counts?.unread ?? 0;
    const serverRowUnread = serverPage.items.find((item) => item.id === conversation.id)?.unread ?? 0;
    expect(serverRowUnread).toBeGreaterThan(0);
    const page = session.page;
    const ui = session.ui;
    await session.context.addInitScript(() => {
        const state = { audioStarts: 0, notifications: 0 };
        (window as unknown as { __rcvAlerts?: typeof state }).__rcvAlerts = state;
        const proto = window.AudioContext?.prototype as unknown as
            | { createOscillator?: () => OscillatorNode }
            | undefined;
        if (proto?.createOscillator !== undefined) {
            const original = proto.createOscillator;
            proto.createOscillator = function (this: AudioContext): OscillatorNode {
                const node = original.call(this);
                const start = node.start.bind(node);
                node.start = ((when?: number) => {
                    state.audioStarts += 1;
                    start(when);
                }) as OscillatorNode["start"];
                return node;
            };
        }
        const nativeNotification = window.Notification;
        if (nativeNotification !== undefined) {
            const tracked = function (
                this: unknown,
                title: string,
                options?: NotificationOptions,
            ): Notification {
                state.notifications += 1;
                return new nativeNotification(title, options);
            } as unknown as typeof Notification;
            Object.defineProperty(window, "Notification", {
                value: tracked,
                configurable: true,
                writable: true,
            });
        }
    });
    const watch = watchPage(page);
    const t0 = Date.now();
    const eventsReady = eventsRequestOf(page, world);
    await session.gotoInbox();
    const eventsRequest = await eventsReady;
    const headers = await streamHeadersOf(eventsRequest);
    const streamSeqs = await readStreamSeqs(eventsRequest.url(), headers, 1_200);
    expect(streamSeqs.filter((seq) => seq <= head)).toEqual([]);
    await waitListReady(ui);
    await expect(ui.row(contact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.rowUnread(contact.name)).toHaveText(String(serverRowUnread), {
        timeout: READY_TIMEOUT,
    });
    const windowEnd = Date.now() + 3_000;
    while (Date.now() < windowEnd) {
        const shell = await readShellInboxCount(ui);
        const rowText = (await ui.rowUnread(contact.name).textContent())?.trim() ?? "";
        expect(shell, "shell unread conversations").toBe(serverUnreadConversations);
        expect(rowText, "row unread badge").toBe(String(serverRowUnread));
        await sleep(150);
    }
    const listFetches = watch.listFetches.filter((at) => at >= t0 && at <= windowEnd).length;
    expect(listFetches).toBeLessThanOrEqual(2);
    const alerts = await page.evaluate(
        () =>
            (window as unknown as { __rcvAlerts?: { audioStarts: number; notifications: number } })
                .__rcvAlerts ?? { audioStarts: -1, notifications: -1 },
    );
    expect(alerts.audioStarts).toBe(0);
    expect(alerts.notifications).toBe(0);
    expectCleanConsole(watch);
    watch.stop();
});

test("[XS-04] reconnect after a dropped event stream replays missed messages once @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const seedText = `xs04 seed ${world.suffix}`;
    const conversation = await inboundConversation(world, "w2", contact, {
        text: seedText,
        id: `xs04-seed-${world.suffix}`,
    });
    const session = actors.a;
    const page = session.page;
    const ui = session.ui;
    await session.context.addInitScript(() => {
        const holder = window as unknown as { __rcvCloseEventStream?: () => boolean };
        const nativeFetch = window.fetch.bind(window);
        holder.__rcvCloseEventStream = () => false;
        window.fetch = (async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.href
                      : input.url;
            if (!url.includes("/events")) {
                return nativeFetch(input, init);
            }
            const response = await nativeFetch(input, init);
            const body = response.body;
            if (body === null) return response;
            const reader = body.getReader();
            holder.__rcvCloseEventStream = () => {
                void reader.cancel().catch(() => undefined);
                return true;
            };
            const stream = new ReadableStream<Uint8Array>({
                async pull(controller) {
                    try {
                        const chunk = await reader.read();
                        if (chunk.done) {
                            controller.close();
                            return;
                        }
                        if (chunk.value !== undefined) controller.enqueue(chunk.value);
                    } catch (error) {
                        controller.error(error);
                    }
                },
                cancel() {
                    return reader.cancel();
                },
            });
            return new Response(stream, {
                status: response.status,
                statusText: response.statusText,
                headers: response.headers,
            });
        }) as typeof fetch;
    });
    let rejectReconnect = true;
    let abortedReconnects = 0;
    await session.context.route("**/admin/v1/orgs/*/events*", async (route) => {
        const request = route.request();
        if (rejectReconnect && request.headers()["last-event-id"] !== undefined) {
            abortedReconnects += 1;
            await route.abort("failed");
            return;
        }
        await route.continue();
    });
    const recorder = await session.createRecorder();
    await session.gotoConversation(conversation.id);
    await waitConversationReady(ui);
    await waitListReady(ui);
    await expect(ui.bubbleText(seedText)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.liveIndicator()).toContainText(t("inbox.live"), { timeout: TIMEOUT });
    const closed = await page.evaluate(() => {
        const holder = window as unknown as { __rcvCloseEventStream?: () => boolean };
        return holder.__rcvCloseEventStream?.() ?? false;
    });
    expect(closed).toBe(true);
    await expect
        .poll(async () => (await ui.liveIndicator().textContent()) ?? "", { timeout: TIMEOUT })
        .toContain(t("inbox.liveReconnecting"));
    await expect.poll(() => abortedReconnects, { timeout: TIMEOUT }).toBeGreaterThanOrEqual(1);
    const firstText = `xs04 first ${world.suffix}`;
    const secondText = `xs04 second ${world.suffix}`;
    await world.inbound("w2", contact, { text: firstText, id: `xs04-first-${world.suffix}` });
    await world.inbound("w2", contact, { text: secondText, id: `xs04-second-${world.suffix}` });
    await expect
        .poll(
            () =>
                recorder.events.filter(
                    (event) =>
                        event.kind === "message.created" &&
                        event.conversation_id === conversation.id &&
                        event.payload.direction === "in",
                ).length,
            { timeout: TIMEOUT },
        )
        .toBeGreaterThanOrEqual(3);
    rejectReconnect = false;
    await expect(ui.bubbleText(firstText)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.bubbleText(secondText)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.messageItem(firstText)).toHaveCount(1, { timeout: TIMEOUT });
    await expect(ui.messageItem(secondText)).toHaveCount(1, { timeout: TIMEOUT });
    await expect(ui.rowPreview(contact.name)).toContainText(secondText, { timeout: TIMEOUT });
    await expect(ui.liveIndicator()).toContainText(t("inbox.live"), { timeout: TIMEOUT });
    expect(abortedReconnects).toBeGreaterThanOrEqual(1);
    await session.context.unroute("**/admin/v1/orgs/*/events*");
    await recorder.stop();
});

test("[XS-05] an event for another conversation leaves the open timeline untouched @reactivity", async ({
    world,
    actors,
}) => {
    const viewedContact = world.contact("c1");
    const otherContact = world.contact("c2");
    const viewed = await inboundConversation(world, "w2", viewedContact, {
        text: `xs05 viewed ${world.suffix}`,
        id: `xs05-viewed-${world.suffix}`,
    });
    const other = await inboundConversation(world, "w2", otherContact, {
        text: `xs05 other ${world.suffix}`,
        id: `xs05-other-${world.suffix}`,
    });
    const session = actors.a;
    const page = session.page;
    const ui = session.ui;
    const watch = watchPage(page);
    await session.gotoConversation(viewed.id);
    await waitConversationReady(ui);
    await waitListReady(ui);
    await expect(ui.bubbleText(`xs05 viewed ${world.suffix}`)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.row(otherContact.name)).toBeVisible({ timeout: TIMEOUT });
    const timelineBefore = await ui.messages().allTextContents();
    const messagesForViewed: string[] = [];
    const onRequest = (request: Request): void => {
        if (request.method() !== "GET") return;
        if (request.url().includes(`/conversations/${encodeURIComponent(viewed.id)}/messages`)) {
            messagesForViewed.push(request.url());
        }
    };
    page.on("request", onRequest);
    const nextText = `xs05 next ${world.suffix}`;
    await world.inbound("w2", otherContact, { text: nextText, id: `xs05-next-${world.suffix}` });
    await expect(ui.rowPreview(otherContact.name)).toContainText(nextText, { timeout: TIMEOUT });
    await sleep(500);
    const timelineAfter = await ui.messages().allTextContents();
    expect(timelineAfter).toEqual(timelineBefore);
    expect(await ui.bubbleText(nextText).count()).toBe(0);
    expect(messagesForViewed).toEqual([]);
    expect(other.id).not.toBe(viewed.id);
    page.off("request", onRequest);
    expectCleanConsole(watch);
    watch.stop();
});

test("[XS-06] a filtered list keeps matching the filter while rows update live @reactivity", async ({
    world,
    actors,
}) => {
    const insideContact = world.contact("c1");
    const outsideContact = world.contact("c2");
    const otherDepartmentContact = world.contact("c3");
    const inside = await inboundConversation(world, "w1", insideContact, {
        text: `xs06 inside ${world.suffix}`,
        id: `xs06-inside-${world.suffix}`,
    });
    await world.actions.assign(world.actors.m, inside.id, "a");
    const outside = await inboundConversation(world, "w1", outsideContact, {
        text: `xs06 outside ${world.suffix}`,
        id: `xs06-outside-${world.suffix}`,
    });
    await world.actions.assign(world.actors.m, outside.id, "b");
    const moved = await inboundConversation(world, "w2", otherDepartmentContact, {
        text: `xs06 moved ${world.suffix}`,
        id: `xs06-moved-${world.suffix}`,
    });
    await world.actions.transfer(world.actors.m, moved.id, "d2");
    const session = actors.a;
    const ui = session.ui;
    const recorder = await session.createRecorder();
    await session.gotoInbox();
    await waitListReady(ui);
    const mineQuery = waitListQuery(session.page, (url) => url.includes("assignee=me"));
    await ui.tabMine().click();
    await mineQuery;
    await applyDepartmentAndStatus(ui, world.departments.d1.id, "open");
    await expect(ui.loadingSkeleton()).toBeHidden({ timeout: READY_TIMEOUT });
    await expect(ui.row(insideContact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.rows()).toHaveCount(1, { timeout: TIMEOUT });
    await expect(ui.row(outsideContact.name)).toHaveCount(0);
    await expect(ui.row(otherDepartmentContact.name)).toHaveCount(0);
    const insideText = `xs06 inside live ${world.suffix}`;
    await world.inbound("w1", insideContact, { text: insideText, id: `xs06-inside-live-${world.suffix}` });
    await expect(ui.rowPreview(insideContact.name)).toContainText(insideText, { timeout: TIMEOUT });
    await expect(ui.rows()).toHaveCount(1, { timeout: TIMEOUT });
    const outsideText = `xs06 outside live ${world.suffix}`;
    await world.inbound("w1", outsideContact, { text: outsideText, id: `xs06-outside-live-${world.suffix}` });
    await recorder.waitFor(
        "message.created",
        (event) => event.conversation_id === outside.id,
        TIMEOUT,
    );
    await sleep(500);
    await expect(ui.rows()).toHaveCount(1, { timeout: TIMEOUT });
    await expect(ui.row(insideContact.name)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.row(outsideContact.name)).toHaveCount(0);
    await expect(ui.row(otherDepartmentContact.name)).toHaveCount(0);
    await expect(ui.rowPreview(insideContact.name)).toContainText(insideText, { timeout: TIMEOUT });
    await recorder.stop();
});

test("[XS-07] changing the filter during an in-flight refresh ends on the new filter @reactivity", async ({
    world,
    actors,
}) => {
    const mineContact = world.contact("c1");
    const otherContact = world.contact("c2");
    const mine = await inboundConversation(world, "w2", mineContact, {
        text: `xs07 mine ${world.suffix}`,
        id: `xs07-mine-${world.suffix}`,
    });
    await world.actions.assume(world.actors.a, mine.id);
    const other = await inboundConversation(world, "w2", otherContact, {
        text: `xs07 other ${world.suffix}`,
        id: `xs07-other-${world.suffix}`,
    });
    await world.actions.assume(world.actors.b, other.id);
    const session = actors.a;
    const ui = session.ui;
    const recorder = await session.createRecorder();
    await session.gotoInbox();
    await waitListReady(ui);
    await expect(ui.row(mineContact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.row(otherContact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    const text = `xs07 live ${world.suffix}`;
    await world.inbound("w2", mineContact, { text, id: `xs07-live-${world.suffix}` });
    await recorder.waitFor(
        "message.created",
        (event) => event.conversation_id === mine.id,
        TIMEOUT,
    );
    await sleep(50);
    const mineQuery = waitListQuery(session.page, (url) => url.includes("assignee=me"));
    await ui.tabMine().click();
    await mineQuery;
    await expect(ui.tabMine()).toHaveAttribute("aria-selected", "true", { timeout: TIMEOUT });
    await expect(ui.loadingSkeleton()).toBeHidden({ timeout: TIMEOUT });
    await expect(ui.row(mineContact.name)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.row(otherContact.name)).toHaveCount(0, { timeout: TIMEOUT });
    await expect(ui.rowPreview(mineContact.name)).toContainText(text, { timeout: TIMEOUT });
    await expect(ui.rows()).toHaveCount(1, { timeout: TIMEOUT });
    await recorder.stop();
});

test("[XS-08] refreshing a loaded page two keeps page-2 rows and moves the updated row to top @reactivity", async ({
    world,
    actors,
}) => {
    test.info().annotations.push({ type: "issue", description: "new" });
    test.fail();
    const seeded = await world.seedConversations(60, {
        line: "w2",
        prefix: `xs08 ${world.suffix}`,
        delayMs: 2,
    });
    const pageTwo = seeded[9];
    const pageOne = seeded[49];
    const stillPageTwo = seeded[4];
    if (pageTwo === undefined || pageOne === undefined || stillPageTwo === undefined) {
        throw new Error("xs08 seed returned too few conversations");
    }
    const session = actors.a;
    const ui = session.ui;
    await session.gotoInbox();
    await waitListReady(ui);
    await expect(ui.rows()).toHaveCount(40, { timeout: READY_TIMEOUT });
    await expect(ui.loadMoreButton()).toBeVisible({ timeout: TIMEOUT });
    await ui.loadMoreButton().click();
    await expect(ui.rows()).toHaveCount(60, { timeout: READY_TIMEOUT });
    const pageTwoText = `xs08 page2 live ${world.suffix}`;
    await world.inbound("w2", pageTwo.contact, {
        text: pageTwoText,
        id: `xs08-page2-${world.suffix}`,
    });
    await expect
        .poll(
            async () => {
                const first = await rowNames(ui).first().textContent().catch(() => null);
                return (first ?? "").trim();
            },
            { timeout: TIMEOUT },
        )
        .toBe(pageTwo.contact.name);
    await expect(ui.rows()).toHaveCount(60, { timeout: TIMEOUT });
    await expect(ui.row(pageTwo.contact.name)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.rowPreview(pageTwo.contact.name)).toContainText(pageTwoText, {
        timeout: TIMEOUT,
    });
    await expect(ui.row(stillPageTwo.contact.name)).toBeVisible({ timeout: TIMEOUT });
    const pageOneText = `xs08 page1 live ${world.suffix}`;
    await world.inbound("w2", pageOne.contact, {
        text: pageOneText,
        id: `xs08-page1-${world.suffix}`,
    });
    await expect
        .poll(
            async () => {
                const first = await rowNames(ui).first().textContent().catch(() => null);
                return (first ?? "").trim();
            },
            { timeout: TIMEOUT },
        )
        .toBe(pageOne.contact.name);
    await expect(ui.rows()).toHaveCount(60, { timeout: TIMEOUT });
    await expect(ui.row(pageTwo.contact.name)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.row(stillPageTwo.contact.name)).toBeVisible({ timeout: TIMEOUT });
});

test("[XS-09] organizations keep their events and list isolated across an org switch @reactivity", async ({
    world,
    actors,
    harness,
}) => {
    const contactX = world.contact("c1");
    const contactY = world.contact("c2");
    const seedX = `xs09 seed x ${world.suffix}`;
    const conversationX = await inboundConversation(world, "w2", contactX, {
        text: seedX,
        id: `xs09-x-seed-${world.suffix}`,
    });
    await world.actions.assign(world.actors.m, conversationX.id, "z");
    const yInstance = `rcv-y-${world.suffix}`;
    const yNumber = "5511999000099";
    await connectOwnerLine(harness, world, "y", yInstance, yNumber, actors.z.actorId);
    await sendLineInbound(world, yInstance, contactY, `xs09-y-seed-${world.suffix}`, `xs09 seed y ${world.suffix}`);
    const findYConversationId = async (): Promise<string> => {
        const page = await world.actions.conversations(world.actors.z, { limit: 200 }, { orgKey: "y" });
        return page.items.find((item) => item.external_peer === contactY.phone)?.id ?? "";
    };
    await expect.poll(findYConversationId, { timeout: READY_TIMEOUT }).not.toBe("");
    const yConversationId = await findYConversationId();
    const aRecorder = await actors.a.createRecorder();
    await actors.a.gotoInbox();
    await waitListReady(actors.a.ui);
    await expect(actors.a.ui.row(contactX.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(actors.a.ui.row(contactY.name)).toHaveCount(0);
    await actors.z.gotoInbox("y");
    await waitListReady(actors.z.ui);
    await expect(actors.z.ui.row(contactY.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await sleep(300);
    const aMark = aRecorder.lastEventId ?? 0;
    const yTrigger = `xs09 y live ${world.suffix}`;
    await sendLineInbound(world, yInstance, contactY, `xs09-y-live-${world.suffix}`, yTrigger);
    await expect(actors.z.ui.rowPreview(contactY.name)).toContainText(yTrigger, {
        timeout: TIMEOUT,
    });
    await sleep(700);
    expect(aRecorder.lastEventId ?? 0).toBe(aMark);
    expect(aRecorder.events.every((event) => event.conversation_id !== yConversationId)).toBe(true);
    await expect(actors.a.ui.row(contactY.name)).toHaveCount(0);
    const zWatch = watchPage(actors.z.page);
    await actors.z.ui.orgSwitcherButton(world.orgs.y.name).click();
    await expect(
        actors.z.page.getByRole("menuitem", { name: world.orgs.x.name, exact: true }),
    ).toBeVisible({ timeout: 15_000 });
    await actors.z.page.getByRole("menuitem", { name: world.orgs.x.name, exact: true }).click();
    await expect(actors.z.page).toHaveURL(
        new RegExp(`/orgs/${world.orgs.x.id.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}/`),
        { timeout: READY_TIMEOUT },
    );
    await actors.z.ui.shellInboxLink().click();
    await waitListReady(actors.z.ui);
    await expect(actors.z.ui.row(contactX.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(actors.z.ui.row(contactY.name)).toHaveCount(0);
    const xEvents = zWatch.eventRequests.filter((url) => url.includes(orgApiPath(world, "x", "/events")));
    await expect.poll(() => xEvents.length, { timeout: TIMEOUT }).toBeGreaterThanOrEqual(1);
    expect(zWatch.eventRequests.every((url) => url.includes(orgApiPath(world, "x", "/events")))).toBe(true);
    const xText = `xs09 x stream ${world.suffix}`;
    await world.inbound("w2", contactX, { text: xText, id: `xs09-x-live-${world.suffix}` });
    await expect(actors.z.ui.rowPreview(contactX.name)).toContainText(xText, { timeout: TIMEOUT });
    const yAfter = `xs09 y after ${world.suffix}`;
    await sendLineInbound(world, yInstance, contactY, `xs09-y-after-${world.suffix}`, yAfter);
    await sleep(700);
    await expect(actors.z.ui.row(contactY.name)).toHaveCount(0);
    expect(aRecorder.events.some((event) => event.conversation_id === yConversationId)).toBe(false);
    zWatch.stop();
    await aRecorder.stop();
});

test("[XS-10] losing a conversation by transfer reaches the previous holder and closes the open view @reactivity", async ({
    world,
    actors,
}) => {
    test.info().annotations.push({ type: "issue", description: "H3" });
    test.fail();
    const contact = world.contact("c1");
    const conversation = await inboundConversation(world, "w2", contact, {
        text: `xs10 seed ${world.suffix}`,
        id: `xs10-seed-${world.suffix}`,
    });
    await world.actions.assume(world.actors.b, conversation.id);
    const session = actors.b;
    const ui = session.ui;
    const recorder = await session.createRecorder();
    await session.gotoConversation(conversation.id);
    await waitConversationReady(ui);
    await waitListReady(ui);
    await expect(ui.row(contact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect.poll(() => tabCount(ui, t("inbox.presetMineShort")), { timeout: READY_TIMEOUT }).toBe(1);
    await world.actions.transfer(world.actors.m, conversation.id, "d2");
    let eventSeen = false;
    try {
        await recorder.waitFor(
            "assignment.changed",
            (event) => event.conversation_id === conversation.id,
            TIMEOUT,
        );
        eventSeen = true;
    } catch {
        eventSeen = false;
    }
    await expect.soft(ui.row(contact.name), "row leaves B's list").toHaveCount(0, {
        timeout: TIMEOUT,
    });
    await expect
        .soft
        .poll(() => tabCount(ui, t("inbox.presetMineShort")), { timeout: TIMEOUT })
        .toBe(0);
    await expect
        .soft
        .poll(() => readDepartmentCount(ui, world.departments.d1.name), { timeout: TIMEOUT })
        .toBe(0);
    await expect
        .soft
        .poll(
            async () => {
                if ((await ui.headerTitle().count()) === 0) {
                    if ((await ui.accessDenied().count()) > 0) return "lost";
                    if ((await session.page.getByText(t("inbox.errorTitle")).count()) > 0) return "lost";
                    return "loading";
                }
                if ((await ui.controlStripWithOwner("queue").count()) > 0) return "updated";
                const tags = await ui.headerTags().allTextContents();
                if (tags.some((tag) => tag.toLowerCase().includes(world.departments.d2.name.toLowerCase()))) {
                    return "updated";
                }
                return "stale";
            },
            { timeout: TIMEOUT },
        )
        .not.toBe("stale");
    expect.soft(eventSeen, "B recorder receives assignment.changed").toBe(true);
    await recorder.stop();
});

test("[XS-11] a transfer into a department reaches that department's queue live @reactivity", async ({
    world,
    actors,
}) => {
    const baselineContact = world.contact("c1");
    const movingContact = world.contact("c2");
    const baseline = await inboundConversation(world, "w2", baselineContact, {
        text: `xs11 baseline ${world.suffix}`,
        id: `xs11-baseline-${world.suffix}`,
    });
    await world.actions.read(world.actors.a, baseline.id, null);
    const moving = await inboundConversation(world, "w2", movingContact, {
        text: `xs11 moving ${world.suffix}`,
        id: `xs11-moving-${world.suffix}`,
    });
    await world.actions.transfer(world.actors.m, moving.id, "d2");
    const session = actors.a;
    const ui = session.ui;
    await session.gotoInbox();
    await waitListReady(ui);
    const departmentQuery = waitListQuery(session.page, (url) =>
        url.includes(`department=${encodeURIComponent(world.departments.d1.id)}`),
    );
    await ui.shellDepartmentItem(world.departments.d1.name).click();
    await departmentQuery;
    await waitListReady(ui);
    await expect(ui.row(baselineContact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.row(movingContact.name)).toHaveCount(0);
    const baselineCounter = await readDepartmentCount(ui, world.departments.d1.name);
    const recorder = await session.createRecorder();
    await sleep(300);
    const mark = recorder.lastEventId ?? 0;
    await world.actions.transfer(world.actors.m, moving.id, "d1");
    let eventSeen = false;
    try {
        await recorder.waitFor(
            (event) =>
                event.seq > mark &&
                event.conversation_id === moving.id &&
                (event.kind === "conversation.updated" || event.kind === "assignment.changed"),
            TIMEOUT,
        );
        eventSeen = true;
    } catch {
        eventSeen = false;
    }
    await expect.soft(ui.row(movingContact.name), "row appears in A's D1 queue").toHaveCount(1, {
        timeout: TIMEOUT,
    });
    await expect
        .soft
        .poll(() => readDepartmentCount(ui, world.departments.d1.name), { timeout: TIMEOUT })
        .toBe(baselineCounter + 1);
    expect.soft(eventSeen, "A recorder receives the transfer event").toBe(true);
    await recorder.stop();
});

test("[XS-12] messages, image, reaction and status change are all present when opening from another screen @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const baseText = `xs12 base ${world.suffix}`;
    const baseId = `xs12-base-${world.suffix}`;
    await world.inbound("w1", contact, { text: baseText, id: baseId });
    const conversation = await findConversationSoon(world, contact, "w1");
    const session = actors.a;
    const page = session.page;
    const ui = session.ui;
    await session.gotoRoute("agents");
    await expect(page).toHaveURL(/\/agents$/, { timeout: READY_TIMEOUT });
    await expect(ui.listRegion()).toHaveCount(0);
    const text = `xs12 text ${world.suffix}`;
    const imageCaption = `xs12 photo ${world.suffix}`;
    const imageName = "xs12-photo.png";
    await world.inbound("w1", contact, { text, id: `xs12-text-${world.suffix}` });
    await world.inbound("w1", contact, {
        image: { mimetype: "image/png", fileName: imageName, bytes: PNG_BYTES },
        text: imageCaption,
        id: `xs12-image-${world.suffix}`,
    });
    await world.inbound("w1", contact, {
        reaction: { targetId: baseId, targetFromMe: false, emoji: "👍" },
        id: `xs12-reaction-${world.suffix}`,
    });
    await world.actions.assume(world.actors.a, conversation.id);
    await expect
        .poll(
            async () => {
                const messages = await world.actions.messages(world.actors.a, conversation.id);
                const hasText = messages.some((message) => message.text === text);
                const hasImage = messages.some(
                    (message) =>
                        message.text === imageCaption &&
                        Array.isArray(message.attachments) &&
                        (message.attachments as unknown[]).length > 0,
                );
                const base = messages.find((message) => message.text === baseText);
                const reactions = JSON.stringify(base?.reactions ?? []);
                const conversationNow = await world.actions.conversation(world.actors.a, conversation.id);
                const assigned = conversationNow.assignee_id === world.actors.a.actorId;
                return hasText && hasImage && reactions.includes("👍") && assigned;
            },
            { timeout: READY_TIMEOUT },
        )
        .toBe(true);
    const watch = watchPage(page);
    await session.gotoInbox();
    await waitListReady(ui);
    await ui.rowLink(contact.name).click();
    await waitConversationReady(ui);
    await expect(ui.headerTitle()).toHaveText(contact.name, { timeout: TIMEOUT });
    await expect(ui.headerSubtitle()).toContainText(t("inbox.channelWhatsapp"), { timeout: TIMEOUT });
    await expect(ui.controlStripWithOwner("human")).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.controlStripTitle()).toHaveText(t("conversation.stripHumanTitle"), {
        timeout: TIMEOUT,
    });
    const agentName = world.integrations.w1.agentName;
    expect(agentName).not.toBeNull();
    if (agentName !== null) {
        await expect(ui.controlStripText()).toContainText(agentName, { timeout: TIMEOUT });
    }
    await expect(ui.composerInput()).toBeEnabled({ timeout: TIMEOUT });
    await expect(ui.bubbleText(baseText)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.bubbleText(text)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.bubbleText(imageCaption)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.messages().locator(".poph-conv-msg__preview-image").first()).toBeVisible({
        timeout: TIMEOUT,
    });
    await expect(ui.bubbleFileName(imageCaption, imageName)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.reactionPill(baseText, "👍", 1)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.panel()).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.panelOwnerValue()).toHaveText(t("conversation.ownerYou"), { timeout: TIMEOUT });
    await expect(ui.panelOwnerStatus()).toHaveText(t("conversation.ownerHumanStatus"), {
        timeout: TIMEOUT,
    });
    await expect(ui.panelContactPeer()).toContainText(contact.phoneFormatted, { timeout: TIMEOUT });
    await expect(ui.panelAttachment(imageName)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect(ui.panelCloseButton()).toBeVisible({ timeout: TIMEOUT });
    expectCleanConsole(watch);
    watch.stop();
});

test("[XS-13] mobile list and conversation update live in both directions @reactivity @matrix", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    await inboundConversation(world, "w2", contact, {
        text: `xs13 seed ${world.suffix}`,
        id: `xs13-seed-${world.suffix}`,
    });
    const session = await actors.a.newContext({ viewport: { width: 390, height: 844 } });
    const page = session.page;
    const ui = session.ui;
    await session.gotoInbox();
    await waitListReady(ui);
    await expect(page.locator(".poph-inbox-mobilebar")).toBeVisible({ timeout: TIMEOUT });
    const listText = `xs13 list ${world.suffix}`;
    await world.inbound("w2", contact, { text: listText, id: `xs13-list-${world.suffix}` });
    await expect(ui.rowPreview(contact.name)).toContainText(listText, { timeout: TIMEOUT });
    await ui.rowLink(contact.name).click();
    await waitConversationReady(ui);
    await expect(ui.bubbleText(listText)).toBeVisible({ timeout: TIMEOUT });
    const viewText = `xs13 view ${world.suffix}`;
    await world.inbound("w2", contact, { text: viewText, id: `xs13-view-${world.suffix}` });
    await expect(ui.bubbleText(viewText)).toBeVisible({ timeout: TIMEOUT });
    await expect(ui.messageItem(viewText)).toHaveCount(1, { timeout: TIMEOUT });
    await page.getByRole("link", { name: t("conversation.backToInbox") }).click();
    await waitListReady(ui);
    await expect(ui.rowPreview(contact.name)).toContainText(viewText, { timeout: TIMEOUT });
    const backText = `xs13 back ${world.suffix}`;
    await world.inbound("w2", contact, { text: backText, id: `xs13-back-${world.suffix}` });
    await expect(ui.rowPreview(contact.name)).toContainText(backText, { timeout: TIMEOUT });
    await expect(page.locator(".poph-inbox-mobilebar")).toBeVisible({ timeout: TIMEOUT });
});

test("[XS-14] every Shell and list counter converges to the server after a scripted sequence @reactivity", async ({
    world,
    actors,
}) => {
    const conversationOne = await inboundConversation(world, "w2", world.contact("c1"), {
        text: `xs14 base 1 ${world.suffix}`,
        id: `xs14-base-1-${world.suffix}`,
    });
    const conversationTwo = await inboundConversation(world, "w2", world.contact("c2"), {
        text: `xs14 base 2 ${world.suffix}`,
        id: `xs14-base-2-${world.suffix}`,
    });
    const conversationThree = await inboundConversation(world, "w2", world.contact("c3"), {
        text: `xs14 base 3 ${world.suffix}`,
        id: `xs14-base-3-${world.suffix}`,
    });
    const sessions = { a: actors.a, b: actors.b, m: actors.m };
    for (const session of Object.values(sessions)) {
        await session.gotoInbox();
        await waitListReady(session.ui);
    }
    await world.inbound("w2", world.contact("c4"), {
        text: `xs14 first ${world.suffix}`,
        id: `xs14-first-${world.suffix}`,
    });
    await world.inbound("w2", world.contact("c5"), {
        text: `xs14 second ${world.suffix}`,
        id: `xs14-second-${world.suffix}`,
    });
    await world.inbound("w2", world.contact("c6"), {
        text: `xs14 third ${world.suffix}`,
        id: `xs14-third-${world.suffix}`,
    });
    await world.actions.assume(world.actors.a, conversationOne.id);
    await world.actions.transfer(world.actors.m, conversationTwo.id, "d2");
    await world.actions.close(world.actors.m, conversationThree.id);
    const mismatches = await waitCountersMatch(world, sessions);
    expect(mismatches).toEqual({ a: [], b: [], m: [] });
});

test("[XS-15] a hidden tab updates the title count and stays current on return without reload @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    const conversation = await inboundConversation(world, "w2", contact, {
        text: `xs15 seed ${world.suffix}`,
        id: `xs15-seed-${world.suffix}`,
    });
    await world.actions.assume(world.actors.a, conversation.id);
    await world.actions.read(world.actors.a, conversation.id, null);
    const session = actors.a;
    const page = session.page;
    const ui = session.ui;
    const watch = watchPage(page);
    await session.gotoInbox();
    await waitListReady(ui);
    await expect(ui.row(contact.name)).toBeVisible({ timeout: READY_TIMEOUT });
    await expect
        .poll(async () => parseTitleCount(await page.title()), { timeout: READY_TIMEOUT })
        .toBe(0);
    const startNavigations = watch.navigationCount();
    await hideDocument(page);
    expect(await page.evaluate(() => document.hidden)).toBe(true);
    const text = `xs15 hidden ${world.suffix}`;
    await world.inbound("w2", contact, { text, id: `xs15-live-${world.suffix}` });
    await expect.poll(async () => parseTitleCount(await page.title()), { timeout: TIMEOUT }).toBe(1);
    await expect.poll(async () => page.title(), { timeout: TIMEOUT }).toMatch(/^\(1\)\s/);
    await showDocument(page);
    expect(await page.evaluate(() => document.hidden)).toBe(false);
    await expect(ui.rowPreview(contact.name)).toContainText(text, { timeout: TIMEOUT });
    await expect(ui.rowUnread(contact.name)).toHaveText("1", { timeout: TIMEOUT });
    expect(watch.navigationCount()).toBe(startNavigations);
    expect(parseTitleCount(await page.title())).toBe(1);
    expectCleanConsole(watch);
    watch.stop();
});

test("[XS-16] an idle stream beyond keep-alive still delivers the next event without reconnect storm @reactivity", async ({
    world,
    actors,
}) => {
    test.setTimeout(180_000);
    const contact = world.contact("c1");
    await inboundConversation(world, "w2", contact, {
        text: `xs16 seed ${world.suffix}`,
        id: `xs16-seed-${world.suffix}`,
    });
    const session = actors.a;
    const page = session.page;
    const ui = session.ui;
    const watch = watchPage(page);
    const eventsReady = eventsRequestOf(page, world);
    await session.gotoInbox();
    await eventsReady;
    await waitListReady(ui);
    await expect.poll(() => watch.eventRequests.length, { timeout: TIMEOUT }).toBe(1);
    await expect(ui.liveIndicator()).toContainText(t("inbox.live"), { timeout: TIMEOUT });
    await page.waitForTimeout(70_000);
    expect(watch.eventRequests.length).toBeLessThanOrEqual(2);
    await expect(ui.liveIndicator()).toContainText(t("inbox.live"), { timeout: TIMEOUT });
    const text = `xs16 wake ${world.suffix}`;
    await world.inbound("w2", contact, { text, id: `xs16-wake-${world.suffix}` });
    await expect(ui.rowPreview(contact.name)).toContainText(text, { timeout: TIMEOUT });
    expect(watch.eventRequests.length).toBeGreaterThanOrEqual(1);
    expect(watch.eventRequests.length).toBeLessThanOrEqual(2);
    expectCleanConsole(watch);
    watch.stop();
});
