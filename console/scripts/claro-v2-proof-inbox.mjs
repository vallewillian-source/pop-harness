import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const ORG = "org_claro";
const EMPTY_ORG = "org_claro_empty";
const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);

const ROLES = {
    bg: "rgb(206, 213, 220)",
    panel: "rgb(206, 213, 220)",
    card: "rgb(194, 202, 210)",
    tile: "rgb(206, 213, 220)",
    control: "rgb(221, 226, 231)",
    field: "rgb(194, 202, 210)",
    active: "rgb(194, 202, 210)",
    chip: "rgb(221, 226, 231)",
    "muted-card": "rgb(67, 74, 82)",
    "success-card": "rgb(13, 84, 48)",
    "text-primary": "rgb(14, 17, 20)",
    "text-secondary": "rgb(43, 49, 56)",
    "text-muted": "rgb(76, 84, 93)",
    line: "rgb(169, 179, 190)",
    hover: "rgb(187, 195, 204)",
    "accent-ink": "rgb(110, 72, 6)",
    danger: "rgb(166, 29, 29)",
    "success-ink": "rgb(31, 122, 74)",
    "info-ink": "rgb(30, 79, 207)",
    "warn-ink": "rgb(110, 72, 6)",
};

const ORGS = [
    {
        id: ORG,
        name: "Aurora Clinic",
        slug: "clinica-aurora",
        status: "active",
        config: {},
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 3_600_000,
    },
    {
        id: EMPTY_ORG,
        name: "Empty Clinic",
        slug: "clinica-vazia",
        status: "active",
        config: {},
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 3_600_000,
    },
];

const AGENTS = [
    {
        id: "ag_bia",
        org_id: ORG,
        name: "Bia Support",
        slug: "bia",
        description: "Answers questions and schedules",
        status: "active",
        provider: "antigravity",
        model: "model-1",
        default_department_id: "dep_recepcao",
        human_handoff_department_id: null,
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 7_200_000,
    },
];

const DEPARTMENTS = [
    {
        id: "dep_recepcao",
        org_id: ORG,
        name: "Reception",
        description: "",
        status: "active",
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    },
    {
        id: "dep_comercial",
        org_id: ORG,
        name: "Sales",
        description: "",
        status: "active",
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    },
];

const MEMBERS = {
    items: [
        {
            department_id: "dep_recepcao",
            actor_ids: ["user:user_ana", "user:user_leo"],
            actors: [
                { actor_id: "user:user_ana", display_name: "Ana Paula" },
                { actor_id: "user:user_leo", display_name: "Leo Quotes" },
            ],
        },
    ],
};

const CONVERSATIONS = [
    {
        id: "conv_queue",
        org_id: ORG,
        agent_id: "ag_bia",
        channel: "whatsapp",
        status: "transferred",
        external_peer: "551199999999",
        client_name: "Ana Paula Ribeiro",
        agent_name: "Bia Support",
        summary: "Booking request",
        target_department_id: "dep_recepcao",
        assignee_id: null,
        owner_type: "queue",
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 600_000,
        transferred_at: NOW - 600_000,
        last_message_at: NOW - 600_000,
        unread: 2,
        last_message: {
            text: "Can you help me tomorrow?",
            at: NOW - 600_000,
            origin: "client",
            author_name: "Ana Paula Ribeiro",
        },
    },
    {
        id: "conv_ai",
        org_id: ORG,
        agent_id: "ag_bia",
        channel: "site",
        status: "open",
        external_peer: null,
        client_name: "Carlos Menezes",
        agent_name: "Bia Support",
        summary: "Quote",
        target_department_id: "dep_comercial",
        assignee_id: null,
        owner_type: "agent",
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 300_000,
        last_message_at: NOW - 300_000,
        unread: 1,
        last_message: {
            text: "How much is it?",
            at: NOW - 300_000,
            origin: "agent",
            author_name: "Bia Support",
        },
    },
    {
        id: "conv_mine",
        org_id: ORG,
        agent_id: "ag_bia",
        channel: "site",
        status: "open",
        external_peer: null,
        client_name: "Juliana Prado",
        agent_name: "Bia Support",
        summary: "Question",
        target_department_id: "dep_recepcao",
        assignee_id: "user_ana",
        assignee: { id: "user_ana", name: "Ana Paula" },
        owner_type: "human",
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 240_000,
        last_message_at: NOW - 240_000,
        last_message: {
            text: "How does it work?",
            at: NOW - 240_000,
            origin: "human",
            author_name: "Ana Paula",
        },
    },
    {
        id: "conv_closed",
        org_id: ORG,
        agent_id: "ag_bia",
        channel: "whatsapp",
        status: "closed",
        external_peer: "551188888888",
        client_name: "Marcos Silva",
        agent_name: "Bia Support",
        summary: "Resolved",
        target_department_id: "dep_recepcao",
        assignee_id: null,
        owner_type: "closed",
        version: 1,
        created_at: NOW - 9_000_000,
        updated_at: NOW - 900_000,
        last_message_at: NOW - 900_000,
        last_message: {
            text: "Thanks!",
            at: NOW - 900_000,
            origin: "client",
            author_name: "Marcos Silva",
        },
    },
];

const MESSAGES = {
    conv_queue: [
        {
            id: "msg_1",
            org_id: ORG,
            conversation_id: "conv_queue",
            direction: "in",
            role: "client",
            origin: "client",
            author_id: null,
            author_name: "Ana Paula Ribeiro",
            text: "Hi, I would like to book an appointment for tomorrow.",
            attachments: [],
            turn_id: null,
            created_at: NOW - 3_600_000,
        },
        {
            id: "msg_2",
            org_id: ORG,
            conversation_id: "conv_queue",
            direction: "out",
            role: "assistant",
            origin: "agent",
            author_id: null,
            author_name: "Bia Support",
            text: "Of course. We have openings at 9:00 and 14:30.",
            attachments: [],
            turn_id: "turn_1",
            created_at: NOW - 3_500_000,
        },
        {
            id: "msg_3",
            org_id: ORG,
            conversation_id: "conv_queue",
            direction: "out",
            role: "agent",
            origin: "human",
            author_id: "user_ana",
            author_name: "Ana Paula",
            text: "Morning is better for you?",
            attachments: [],
            turn_id: null,
            created_at: NOW - 900_000,
        },
        {
            id: "msg_4",
            org_id: ORG,
            conversation_id: "conv_queue",
            direction: "in",
            role: "client",
            origin: "client",
            author_id: null,
            author_name: "Ana Paula Ribeiro",
            text: "Can you help me tomorrow?",
            attachments: [],
            turn_id: null,
            created_at: NOW - 600_000,
        },
    ],
    conv_mine: [
        {
            id: "msg_5",
            org_id: ORG,
            conversation_id: "conv_mine",
            direction: "in",
            role: "client",
            origin: "client",
            author_id: null,
            author_name: "Juliana Prado",
            text: "How does it work?",
            attachments: [],
            turn_id: null,
            created_at: NOW - 600_000,
        },
        {
            id: "msg_6",
            org_id: ORG,
            conversation_id: "conv_mine",
            direction: "out",
            role: "assistant",
            origin: "agent",
            author_id: null,
            author_name: "Bia Support",
            text: "It takes about fifteen minutes.",
            attachments: [],
            turn_id: "turn_2",
            created_at: NOW - 300_000,
        },
        {
            id: "msg_7",
            org_id: ORG,
            conversation_id: "conv_mine",
            direction: "out",
            role: "agent",
            origin: "human",
            author_id: "user_ana",
            author_name: "Ana Paula",
            text: "See you at nine.",
            attachments: [],
            turn_id: null,
            created_at: NOW - 240_000,
        },
    ],
};

const INTERNAL_CONVERSATIONS = [
    {
        id: "int_1",
        org_id: ORG,
        channel: "internal",
        title: "Reception team",
        type: "group",
        created_by: "user_ana",
        participants: [
            { actor_id: "user_ana", role: "creator", added_at: NOW - 86_400_000, display_name: "Ana Paula" },
            { actor_id: "user_leo", role: "member", added_at: NOW - 86_400_000, display_name: "Leo Quotes" },
        ],
        created_at: NOW - 86_400_000,
        updated_at: NOW - 120_000,
        last_message_at: NOW - 120_000,
        unread: 1,
        last_message: {
            id: "intmsg_2",
            author_id: "user_leo",
            author_name: "Leo Quotes",
            text: "I will take the afternoon shift.",
            created_at: NOW - 120_000,
        },
    },
    {
        id: "int_2",
        org_id: ORG,
        channel: "internal",
        title: null,
        type: "direct",
        created_by: "user_ana",
        participants: [
            { actor_id: "user_ana", role: "creator", added_at: NOW - 86_400_000, display_name: "Ana Paula" },
            { actor_id: "user_leo", role: "member", added_at: NOW - 86_400_000, display_name: "Leo Quotes" },
        ],
        created_at: NOW - 86_400_000,
        updated_at: NOW - 240_000,
        last_message_at: NOW - 240_000,
        last_message: {
            id: "intmsg_1",
            author_id: "user_ana",
            author_name: "Ana Paula",
            text: "Can you cover the desk?",
            created_at: NOW - 240_000,
        },
    },
];

const INTERNAL_MESSAGES = [
    {
        id: "intmsg_1",
        org_id: ORG,
        conversation_id: "int_1",
        channel: "internal",
        author_id: "user_ana",
        author_name: "Ana Paula",
        text: "Can you cover the front desk this afternoon?",
        attachments: [],
        created_at: NOW - 300_000,
    },
    {
        id: "intmsg_2",
        org_id: ORG,
        conversation_id: "int_1",
        channel: "internal",
        author_id: "user_leo",
        author_name: "Leo Quotes",
        text: "I will take the afternoon shift.",
        attachments: [],
        created_at: NOW - 120_000,
    },
];

const UI_CONFIG = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "token",
    pop_auth: false,
};

const SESSION = {
    token: "pophg_proof",
    scope: "global",
    orgs: ORGS,
    kind: "human",
    role: "admin",
    level: "admin",
    user: {
        id: "user_ana",
        email: "ana@example.com",
        display_name: "Ana Paula",
        organizations: [{ org_id: ORG, roles: ["admin"] }],
    },
};

function json(body, status = 200) {
    return { status, contentType: "application/json", body: JSON.stringify(body) };
}

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

async function routeRequest(route, scenario) {
    const url = new URL(route.request().url());
    const requestPath = url.pathname;
    const method = route.request().method();
    if (requestPath === "/admin/v1/ui-config") return route.fulfill(json(UI_CONFIG));
    if (requestPath === "/healthz") return route.fulfill(json({ status: "ok", version: "proof" }));
    if (requestPath === "/admin/v1/orgs") {
        return route.fulfill(json({ items: ORGS.map((org) => ({ ...org, agents_active_count: 1 })) }));
    }
    if (requestPath === "/v1/auth/refresh") {
        return route.fulfill(
            json({
                access_token: SESSION.token,
                token_type: "bearer",
                expires_in: 3600,
                user: SESSION.user,
            }),
        );
    }
    const orgMatch = requestPath.match(/^\/admin\/v1\/orgs\/([^/]+)(\/.*)?$/);
    if (orgMatch) {
        const orgId = decodeURIComponent(orgMatch[1]);
        const rest = orgMatch[2] ?? "";
        const empty = orgId === EMPTY_ORG || scenario.empty === true;
        if (rest === "") return route.fulfill(json(ORGS.find((org) => org.id === orgId) ?? ORGS[0]));
        if (rest === "/agents") return route.fulfill(json({ items: empty ? [] : AGENTS }));
        if (rest === "/knowledge") return route.fulfill(json({ items: [], next_cursor: null }));
        if (rest === "/products") return route.fulfill(json({ items: [] }));
        if (rest === "/departments") return route.fulfill(json({ items: empty ? [] : DEPARTMENTS }));
        if (rest === "/members") return route.fulfill(json(empty ? { items: [] } : MEMBERS));
        if (rest === "/department-invites") return route.fulfill(json({ invites: [] }));
        if (rest === "/events") {
            if (scenario.events === "retry") return route.fulfill(json({ code: "unavailable" }, 503));
            return undefined;
        }
        if (rest === "/conversations/department-counts") {
            return route.fulfill(json({ departments: [] }));
        }
        if (rest === "/conversations" && method === "GET") {
            if (scenario.delayList) await sleep(scenario.delayList);
            if (scenario.denied) return route.fulfill(json({ code: "forbidden", message: "forbidden" }, 403));
            if (empty) {
                return route.fulfill(
                    json({
                        items: [],
                        next_cursor: null,
                        counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0 },
                    }),
                );
            }
            return route.fulfill(
                json({
                    items: CONVERSATIONS,
                    next_cursor: null,
                    counts: { all: 4, queue: 1, mine: 1, ai: 1, unread: 3 },
                }),
            );
        }
        const conversationMatch = rest.match(/^\/conversations\/([^/]+)(\/.*)?$/);
        if (conversationMatch) {
            const id = decodeURIComponent(conversationMatch[1]);
            const tail = conversationMatch[2] ?? "";
            const found = CONVERSATIONS.find((item) => item.id === id) ?? CONVERSATIONS[0];
            if (tail === "" && method === "GET") return route.fulfill(json(found));
            if (tail === "/messages" && method === "GET") {
                if (scenario.delayMs) await sleep(scenario.delayMs);
                if (scenario.denied) return route.fulfill(json({ code: "forbidden" }, 403));
                const items = scenario.messagesEmpty ? [] : (MESSAGES[found.id] ?? []);
                return route.fulfill(json({ items, next_cursor: null }));
            }
            if (tail === "/turns") return route.fulfill(json({ items: [], next_cursor: null }));
            if (tail === "/read" && method === "POST") {
                return route.fulfill(
                    json({ conversation_id: id, actor_id: "user_ana", last_read_message_id: null, updated_at: NOW }),
                );
            }
        }
        if (rest === "/internal-conversations" && method === "GET") {
            if (scenario.delayMs) await sleep(scenario.delayMs);
            if (scenario.denied) return route.fulfill(json({ code: "forbidden" }, 403));
            return route.fulfill(
                json({ items: empty ? [] : INTERNAL_CONVERSATIONS, next_cursor: null }),
            );
        }
        const internalMatch = rest.match(/^\/internal-conversations\/([^/]+)(\/.*)?$/);
        if (internalMatch) {
            const id = decodeURIComponent(internalMatch[1]);
            const tail = internalMatch[2] ?? "";
            const found = INTERNAL_CONVERSATIONS.find((item) => item.id === id) ?? INTERNAL_CONVERSATIONS[0];
            if (tail === "" && method === "GET") return route.fulfill(json(found));
            if (tail === "/messages" && method === "GET") {
                if (scenario.delayMs) await sleep(scenario.delayMs);
                if (scenario.denied) return route.fulfill(json({ code: "forbidden" }, 403));
                const items = scenario.messagesEmpty
                    ? []
                    : INTERNAL_MESSAGES.filter((message) => message.conversation_id === found.id);
                return route.fulfill(json({ items, next_cursor: null }));
            }
            if (tail === "/read" && method === "POST") {
                return route.fulfill(
                    json({ conversation_id: id, actor_id: "user_ana", last_read_message_id: null, updated_at: NOW }),
                );
            }
        }
    }
    if (requestPath.startsWith("/admin/") || requestPath.startsWith("/v1/")) {
        return route.fulfill(json({ items: [], next_cursor: null }));
    }
    return route.continue();
}

async function openPage(browser, theme, scenario = {}, viewport = { width: 1920, height: 1080 }, mobile = false) {
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
        isMobile: mobile,
        hasTouch: mobile,
    });
    await context.addInitScript(
        ({ theme, session, mobile }) => {
            localStorage.setItem("poph-console.theme", theme);
            localStorage.setItem("poph-console.rail", mobile ? "collapsed" : "expanded");
            localStorage.setItem("poph-console.locale", "en-US");
            localStorage.setItem("poph-console.inbox-panel", "open");
            localStorage.setItem("poph-console.mode", "advanced");
            sessionStorage.setItem("poph-console.sessao", JSON.stringify(session));
        },
        { theme, session: SESSION, mobile },
    );
    const page = await context.newPage();
    await page.clock.setFixedTime(new Date(NOW));
    await page.route("**/*", (route) => routeRequest(route, scenario));
    return { context, page };
}

async function stabilize(page) {
    await page.addStyleTag({
        content:
            "*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important}",
    });
    await page.evaluate(() => document.fonts.ready);
}

function normalizeColor(value) {
    const text = (value ?? "").trim();
    if (text === "" || text === "transparent" || text === "rgba(0, 0, 0, 0)") return "transparent";
    return text;
}

async function measure(page, specs) {
    const values = {};
    for (const spec of specs) {
        const value = await page.evaluate(
            ({ selector, property }) => {
                const element = document.querySelector(selector);
                if (element === null) return null;
                return getComputedStyle(element)[property] ?? null;
            },
            { selector: spec.selector, property: spec.property ?? "backgroundColor" },
        );
        values[spec.name] = {
            role: spec.role,
            property: spec.property ?? "backgroundColor",
            value: value === null ? null : normalizeColor(value),
        };
    }
    return values;
}

async function screenshot(page, out, theme, view) {
    const file = `${theme}-${view}.png`;
    const target = path.join(out, file);
    await page.screenshot({ path: target, animations: "disabled" });
    const digest = createHash("sha256").update(await readFile(target)).digest("hex");
    return { file, sha256: digest };
}

const getArg = (name, fallback) => {
    const args = process.argv.slice(2);
    const index = args.indexOf(`--${name}`);
    return index === -1 ? fallback : (args[index + 1] ?? fallback);
};
const OUT = path.resolve(getArg("out", "claro-v2-proof-inbox"));
const THEMES = getArg("themes", "light,dark").split(",");
const BASELINE = getArg("baseline", "");
const COMPARE = getArg("compare", "");
const BASE_URL = getArg("base-url", "http://127.0.0.1:5199");

async function captureInboxList(browser, theme, view, scenario = {}) {
    const { context, page } = await openPage(browser, theme, scenario);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    if (scenario.delayList) {
        await page.waitForSelector(".poph-inbox-skeleton__row", { timeout: 20_000 });
    } else {
        await page.waitForSelector(".poph-conv-item", { timeout: 20_000 });
    }
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "inbox-column", selector: ".poph-inbox", role: "panel" },
        { name: "workspace-centre", selector: ".poph-inbox-workspace__centre", role: "bg" },
        { name: "search-box", selector: ".poph-inbox-searchline .sofa-search-field__box", role: "field" },
        { name: "filter-button", selector: ".poph-inbox-filter__button", role: "control" },
        { name: "tab-active", selector: ".poph-inbox-tab--active", role: "unchanged", property: "color" },
        { name: "list-title", selector: ".poph-inbox-head__title", role: "text-primary", property: "color" },
        { name: "empty-centre-title", selector: ".poph-inbox-workspace__empty-title", role: "text-primary", property: "color" },
        { name: "empty-centre-text", selector: ".poph-inbox-workspace__empty-description", role: "text-muted", property: "color" },
    ];
    if (!scenario.delayList) {
        specs.push({ name: "list-preview", selector: ".poph-conv-item--read .poph-conv-item__preview", role: "text-muted", property: "color" });
        specs.push({ name: "unread-chip", selector: ".poph-conv-item--ai .poph-conv-item__unread", role: "chip" });
    }
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInboxEmpty(browser, theme, view) {
    const { context, page } = await openPage(browser, theme, { empty: true });
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await page.waitForSelector(".poph-list-empty", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "inbox-column", selector: ".poph-inbox", role: "panel" },
        { name: "workspace-centre", selector: ".poph-inbox-workspace__centre", role: "bg" },
        { name: "empty-title", selector: ".poph-list-empty__title", role: "text-primary", property: "color" },
        { name: "empty-description", selector: ".poph-list-empty__description", role: "text-secondary", property: "color" },
        { name: "empty-icon-halo", selector: ".poph-list-empty__icon", role: "unchanged" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInboxDenied(browser, theme, view) {
    const { context, page } = await openPage(browser, theme, { denied: true });
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await page.waitForSelector(".sofa-state", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "denied-state", selector: ".poph-inbox-body > .sofa-state", role: "card" },
        { name: "denied-title", selector: ".sofa-state__title", role: "text-primary", property: "color" },
        { name: "denied-description", selector: ".sofa-state__description", role: "text-secondary", property: "color" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInboxReconnecting(browser, theme, view) {
    const { context, page } = await openPage(browser, theme, { events: "retry" });
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await page.waitForSelector(".poph-inbox-feed", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "feed-banner", selector: ".poph-inbox-feed", role: "unchanged" },
        { name: "live-indicator", selector: ".poph-inbox-live .sofa-status-indicator", role: "accent-ink", property: "color" },
        { name: "search-box", selector: ".poph-inbox-searchline .sofa-search-field__box", role: "field" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInboxFilter(browser, theme, view) {
    const { context, page } = await openPage(browser, theme);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-item", { timeout: 20_000 });
    await page.locator(".poph-inbox-filter__button").click();
    await page.waitForSelector(".poph-inbox-filter__panel", { timeout: 10_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "filter-popover", selector: ".poph-inbox-filter__panel", role: "unchanged" },
        { name: "filter-chip", selector: ".poph-inbox-filter__panel .sofa-filter-chip", role: "unchanged" },
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "search-box", selector: ".poph-inbox-searchline .sofa-search-field__box", role: "field" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureConversation(browser, theme, view, conversationId, scenario = {}, extras = {}) {
    const { context, page } = await openPage(browser, theme, scenario);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox/${conversationId}`, { waitUntil: "load" });
    if (scenario.delayMs) {
        await page.waitForSelector(".poph-conv-loading, .poph-conv-skeleton", { timeout: 20_000 });
    } else if (scenario.messagesEmpty) {
        await page.waitForSelector(".poph-conv-empty", { timeout: 20_000 });
    } else {
        await page.waitForSelector(".poph-conv-msg", { timeout: 20_000 });
    }
    if (extras.assign) {
        await page.locator(".poph-conv-head__more").click();
        await page.waitForSelector(".sofa-menu__item", { timeout: 10_000 });
        await page.locator(".sofa-menu__item", { hasText: "Assign" }).first().click();
        await page.waitForSelector(".sofa-modal", { timeout: 10_000 });
    }
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "conversation-head", selector: ".poph-conv-head", role: "card" },
        { name: "head-subtitle", selector: ".poph-conv-head__subtitle", role: "muted-card", property: "color" },
        { name: "head-tag", selector: ".poph-conv-head .sofa-tag", role: "chip" },
        { name: "control-strip", selector: ".poph-conv-strip", role: "unchanged" },
        { name: "selected-row", selector: ".poph-conv-item__row[aria-current=\"page\"]", role: "active" },
        { name: "workspace-centre", selector: ".poph-inbox-workspace__centre", role: "bg" },
        { name: "workspace-panel", selector: ".poph-inbox-workspace__panel", role: "panel" },
        { name: "panel-section", selector: ".poph-inbox-panel__section", role: "card" },
        { name: "panel-title", selector: ".poph-inbox-panel__title", role: "muted-card", property: "color" },
        { name: "panel-fact-key", selector: ".poph-inbox-panel__fact dt", role: "muted-card", property: "color" },
        { name: "composer", selector: ".poph-conv-composer", role: "field" },
        { name: "composer-field", selector: ".poph-conv-composer__field.sofa-textarea", role: "field" },
        { name: "composer-hint", selector: ".poph-conv-composer__hint", role: "muted-card", property: "color" },
    ];
    if (!scenario.delayMs && !scenario.messagesEmpty) {
        specs.push(
            { name: "bubble-in", selector: ".poph-conv-msg--in .poph-conv-msg__card", role: "card" },
            { name: "bubble-agent", selector: ".poph-conv-msg--agent .poph-conv-msg__card", role: "unchanged" },
            { name: "bubble-human", selector: ".poph-conv-msg--human .poph-conv-msg__card", role: "unchanged" },
            { name: "bubble-in-time", selector: ".poph-conv-msg--in .poph-conv-msg__time", role: "muted-card", property: "color" },
        );
    }
    if (conversationId === "conv_mine") {
        specs.push({ name: "panel-owner-success", selector: ".poph-inbox-panel__owner-status", role: "success-card", property: "color" });
    }
    if (extras.assign) {
        specs.push({ name: "assign-modal", selector: ".sofa-modal", role: "unchanged" });
        specs.push({ name: "assign-title", selector: ".sofa-modal__title", role: "unchanged", property: "color" });
    }
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInternalList(browser, theme, view, scenario = {}) {
    const { context, page } = await openPage(browser, theme, scenario);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox/internal`, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-item", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "inbox-column", selector: ".poph-inbox", role: "panel" },
        { name: "search-box", selector: ".poph-inbox-searchline .sofa-search-field__box", role: "field" },
        { name: "new-button", selector: ".poph-inbox-head__new", role: "control" },
        { name: "group-badge", selector: ".poph-conv-item__badge--group", role: "chip" },
        { name: "list-title", selector: ".poph-inbox-head__title", role: "text-primary", property: "color" },
        { name: "list-preview", selector: ".poph-conv-item--read .poph-conv-item__preview", role: "text-muted", property: "color" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureInternalConversation(browser, theme, view) {
    const { context, page } = await openPage(browser, theme);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox/internal/int_1`, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-msg", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "conversation-head", selector: ".poph-conv-head", role: "card" },
        { name: "head-subtitle", selector: ".poph-conv-head__subtitle", role: "muted-card", property: "color" },
        { name: "head-tag", selector: ".poph-conv-head .sofa-tag", role: "chip" },
        { name: "selected-row", selector: ".poph-conv-item__row[aria-current=\"page\"]", role: "active" },
        { name: "bubble-neutral", selector: ".poph-internal-conv .poph-conv-msg--human .poph-conv-msg__card", role: "card" },
        { name: "bubble-time", selector: ".poph-conv-msg__time", role: "muted-card", property: "color" },
        { name: "composer", selector: ".poph-conv-composer", role: "field" },
        { name: "composer-field", selector: ".poph-conv-composer__field.sofa-textarea", role: "field" },
        { name: "composer-hint", selector: ".poph-conv-composer__hint", role: "muted-card", property: "color" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureParticipants(browser, theme, view) {
    const { context, page } = await openPage(browser, theme);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox/internal/int_1`, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-msg", { timeout: 20_000 });
    await page.locator("button", { hasText: "Participants" }).first().click();
    await page.waitForSelector(".sofa-drawer", { timeout: 10_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "participants-drawer", selector: ".sofa-drawer", role: "unchanged" },
        { name: "participant-item", selector: ".poph-internal-participants__item", role: "unchanged" },
        { name: "participant-name", selector: ".poph-internal-participants__name", role: "unchanged", property: "color" },
        { name: "conversation-head", selector: ".poph-conv-head", role: "card" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureMobileList(browser, theme, view) {
    const { context, page } = await openPage(browser, theme, {}, { width: 390, height: 844 }, true);
    await page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-item", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "mobile-bar", selector: ".poph-inbox-mobilebar", role: "panel" },
        { name: "workspace-list", selector: ".poph-inbox-workspace__list", role: "panel" },
        { name: "search-box", selector: ".poph-inbox-searchline .sofa-search-field__box", role: "field" },
        { name: "filter-button", selector: ".poph-inbox-filter__label", role: "control" },
        { name: "list-title", selector: ".poph-inbox-head__title", role: "text-primary", property: "color" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function captureMobileConversation(browser, theme, view, internal = false) {
    const { context, page } = await openPage(browser, theme, {}, { width: 390, height: 844 }, true);
    const route = internal ? `${BASE_URL}/orgs/${ORG}/inbox/internal/int_1` : `${BASE_URL}/orgs/${ORG}/inbox/conv_queue`;
    await page.goto(route, { waitUntil: "load" });
    await page.waitForSelector(".poph-conv-msg", { timeout: 20_000 });
    await stabilize(page);
    await page.waitForTimeout(500);
    const specs = [
        { name: "conversation-head", selector: ".poph-conv-head", role: "card" },
        { name: "head-subtitle", selector: ".poph-conv-head__subtitle", role: "muted-card", property: "color" },
        {
            name: "bubble-neutral",
            selector: internal
                ? ".poph-internal-conv .poph-conv-msg--human .poph-conv-msg__card"
                : ".poph-conv-msg--in .poph-conv-msg__card",
            role: "card",
        },
        { name: "composer", selector: ".poph-conv-composer", role: "field" },
        { name: "composer-field", selector: ".poph-conv-composer__field.sofa-textarea", role: "field" },
    ];
    const values = await measure(page, specs);
    const shot = await screenshot(page, OUT, theme, view);
    await context.close();
    return { values, shot };
}

async function capture(theme, browser) {
    const styles = {};
    const screenshots = {};
    const run = async (view, fn) => {
        const result = await fn();
        styles[view] = result.values;
        screenshots[view] = result.shot;
        console.log(`captured ${theme} ${view}`);
    };

    await run("inbox-list", () => captureInboxList(browser, theme, "inbox-list"));
    await run("inbox-list-empty", () => captureInboxEmpty(browser, theme, "inbox-list-empty"));
    await run("inbox-list-loading", () =>
        captureInboxList(browser, theme, "inbox-list-loading", { delayList: 2500 }),
    );
    await run("inbox-list-denied", () => captureInboxDenied(browser, theme, "inbox-list-denied"));
    await run("inbox-list-reconnecting", () =>
        captureInboxReconnecting(browser, theme, "inbox-list-reconnecting"),
    );
    await run("inbox-filter", () => captureInboxFilter(browser, theme, "inbox-filter"));
    await run("inbox-conversation", () =>
        captureConversation(browser, theme, "inbox-conversation", "conv_queue"),
    );
    await run("inbox-conversation-mine", () =>
        captureConversation(browser, theme, "inbox-conversation-mine", "conv_mine"),
    );
    await run("inbox-conversation-empty", () =>
        captureConversation(browser, theme, "inbox-conversation-empty", "conv_queue", { messagesEmpty: true }),
    );
    await run("inbox-conversation-loading", () =>
        captureConversation(browser, theme, "inbox-conversation-loading", "conv_queue", { delayMs: 2500 }),
    );
    await run("inbox-assign", () =>
        captureConversation(browser, theme, "inbox-assign", "conv_queue", {}, { assign: true }),
    );
    await run("internal-list", () => captureInternalList(browser, theme, "internal-list"));
    await run("internal-conversation", () =>
        captureInternalConversation(browser, theme, "internal-conversation"),
    );
    await run("internal-participants", () => captureParticipants(browser, theme, "internal-participants"));
    await run("mobile-inbox-list", () => captureMobileList(browser, theme, "mobile-inbox-list"));
    await run("mobile-inbox-conversation", () =>
        captureMobileConversation(browser, theme, "mobile-inbox-conversation"),
    );
    await run("mobile-internal-conversation", () =>
        captureMobileConversation(browser, theme, "mobile-internal-conversation", true),
    );

    return { styles, screenshots };
}

function lightMatrix(styles) {
    const rows = [];
    for (const [view, samples] of Object.entries(styles)) {
        for (const [name, sample] of Object.entries(samples)) {
            const expected = sample.role === "unchanged" ? null : ROLES[sample.role];
            rows.push({
                view,
                sample: name,
                role: sample.role,
                property: sample.property,
                expected,
                measured: sample.value,
                ok: expected === null ? null : sample.value === expected,
            });
        }
    }
    return rows;
}

async function main() {
    await mkdir(OUT, { recursive: true });
    const browser = await chromium.launch({
        executablePath: CHROME,
        headless: true,
        args: [
            "--force-device-scale-factor=1",
            "--force-color-profile=srgb",
            "--disable-gpu",
            "--disable-lcd-text",
            "--disable-font-subpixel-positioning",
            "--font-render-hinting=none",
            "--hide-scrollbars",
            "--disable-partial-raster",
            "--run-all-compositor-stages-before-draw",
        ],
    });
    const summary = { generated_at: new Date().toISOString(), base_url: BASE_URL, themes: {} };
    const warm = await openPage(browser, "dark");
    await warm.page.goto(`${BASE_URL}/orgs/${ORG}/inbox`, { waitUntil: "load" });
    await warm.page.waitForSelector(".poph-conv-item", { timeout: 20_000 });
    await warm.page.evaluate(() => document.fonts.ready);
    await warm.page.waitForTimeout(500);
    await warm.context.close();
    const captured = {};
    for (const theme of THEMES) {
        captured[theme] = await capture(theme, browser);
        await writeFile(
            path.join(OUT, `${theme}-styles.json`),
            `${JSON.stringify(captured[theme].styles, null, 2)}\n`,
        );
        await writeFile(
            path.join(OUT, `${theme}-screenshots.json`),
            `${JSON.stringify(captured[theme].screenshots, null, 2)}\n`,
        );
        summary.themes[theme] = Object.keys(captured[theme].styles).length;
    }
    await browser.close();

    if (captured.light) {
        const matrix = lightMatrix(captured.light.styles);
        const failures = matrix.filter((row) => row.ok === false);
        const rows = [
            "| view | sample | role | property | expected | measured | ok |",
            "| --- | --- | --- | --- | --- | --- | --- |",
            ...matrix.map(
                (row) =>
                    `| ${row.view} | ${row.sample} | ${row.role} | ${row.property} | ${row.expected ?? "unchanged"} | ${row.measured ?? "missing"} | ${row.ok === null ? "n/a" : row.ok ? "yes" : "NO"} |`,
            ),
        ];
        await writeFile(path.join(OUT, "light-matrix.json"), `${JSON.stringify(matrix, null, 2)}\n`);
        await writeFile(path.join(OUT, "light-matrix.md"), `${rows.join("\n")}\n`);
        summary.light = { checks: matrix.length, failures: failures.length, rows: matrix };
        console.log(`light checks: ${matrix.length}, failures: ${failures.length}`);
        for (const row of failures) {
            console.log(`  ${row.view} ${row.sample} (${row.role}): expected ${row.expected}, measured ${row.measured}`);
        }
    }

    if (COMPARE !== "") {
        const baselineDark = JSON.parse(await readFile(path.join(COMPARE, "dark-styles.json"), "utf8"));
        const baselineDarkShots = JSON.parse(await readFile(path.join(COMPARE, "dark-screenshots.json"), "utf8"));
        const differences = [];
        for (const [view, samples] of Object.entries(captured.dark.styles)) {
            for (const [name, sample] of Object.entries(samples)) {
                const base = baselineDark[view]?.[name]?.value ?? null;
                if (base !== sample.value) {
                    differences.push({ view, sample: name, base, candidate: sample.value });
                }
            }
        }
        const screenshots = [];
        for (const [view, shot] of Object.entries(captured.dark.screenshots)) {
            const base = baselineDarkShots[view]?.sha256 ?? null;
            screenshots.push({ view, same: base === shot.sha256, base, candidate: shot.sha256 });
        }
        summary.dark_compare = { style_differences: differences, screenshots };
        await writeFile(path.join(OUT, "dark-compare.json"), `${JSON.stringify(summary.dark_compare, null, 2)}\n`);
        console.log(`dark style differences: ${differences.length}`);
        for (const difference of differences) {
            console.log(`  ${difference.view} ${difference.sample}: ${difference.base} -> ${difference.candidate}`);
        }
        for (const shot of screenshots) {
            console.log(`dark screenshot ${shot.view}: ${shot.same ? "identical" : "different"}`);
        }
    }

    if (captured.light && COMPARE !== "") {
        const baselineLight = JSON.parse(await readFile(path.join(COMPARE, "light-styles.json"), "utf8"));
        const unchanged = [];
        for (const [view, samples] of Object.entries(captured.light.styles)) {
            for (const [name, sample] of Object.entries(samples)) {
                if (sample.role !== "unchanged") continue;
                const base = baselineLight[view]?.[name]?.value ?? null;
                unchanged.push({ view, sample: name, same: base === sample.value, base, candidate: sample.value });
            }
        }
        summary.unchanged_light = unchanged;
        await writeFile(path.join(OUT, "unchanged-light.json"), `${JSON.stringify(unchanged, null, 2)}\n`);
        console.log(`unchanged light samples: ${unchanged.filter((row) => !row.same).length} differences`);
        for (const row of unchanged.filter((entry) => !entry.same)) {
            console.log(`  ${row.view} ${row.sample}: ${row.base} -> ${row.candidate}`);
        }
    }

    await writeFile(
        path.join(OUT, "summary.json"),
        `${JSON.stringify({ ...summary, baseline: BASELINE, compare: COMPARE }, null, 2)}\n`,
    );
    console.log(`evidence written to ${OUT}`);
}

main().catch((error) => {
    console.error(error);
    process.exit(1);
});
