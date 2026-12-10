import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const ORG = "org_claro";
const EMPTY_ORG = "org_claro_empty";
const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);

const LIGHT = {
    "bg": "rgb(206, 213, 220)",
    "surface-panel": "rgb(206, 213, 220)",
    "surface-card": "rgb(194, 202, 210)",
    "surface-card-tile": "rgb(206, 213, 220)",
    "surface-card-control": "rgb(206, 213, 220)",
    "surface-panel-field": "rgb(194, 202, 210)",
    "surface-panel-active": "rgb(194, 202, 210)",
    "surface-panel-chip": "rgb(206, 213, 220)",
    "text-muted-card": "rgb(67, 74, 82)",
    "success-text-card": "rgb(13, 84, 48)",
    "text-primary": "rgb(14, 17, 20)",
    "text-secondary": "rgb(43, 49, 56)",
    "text-muted": "rgb(76, 84, 93)",
    "line": "rgb(169, 179, 190)",
    "hover": "rgb(187, 195, 204)",
    "accent-ink": "rgb(110, 72, 6)",
    "rail-hover": "rgb(187, 195, 204)",
    "danger": "rgb(166, 29, 29)",
    "success": "rgb(31, 122, 74)",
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
    {
        id: "ag_leo",
        org_id: ORG,
        name: "Leo Quotes",
        slug: "leo",
        description: "Builds quotes",
        status: "active",
        provider: "antigravity",
        model: "model-1",
        default_department_id: "dep_comercial",
        human_handoff_department_id: null,
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 172_800_000,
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
    {
        id: "dep_financeiro",
        org_id: ORG,
        name: "Finance",
        description: "",
        status: "active",
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    },
];

const INTEGRATIONS = {
    ag_bia: [
        {
            id: "int_bia",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: null,
        },
    ],
    ag_leo: [
        {
            id: "int_leo",
            kind: "site",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: null,
        },
    ],
};

const TESTS = {
    ag_bia: [
        {
            id: "tc_bia",
            org_id: ORG,
            agent_id: "ag_bia",
            channel: "web",
            status: "open",
            summary: null,
            version: 1,
            message_count: 5,
            created_at: NOW - 3_600_000,
            updated_at: NOW - 120_000,
            last_message_at: NOW - 120_000,
        },
    ],
    ag_leo: [],
};

const CONVERSATIONS = [
    {
        id: "conv_1",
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
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 600_000,
        transferred_at: NOW - 600_000,
        last_message_at: NOW - 600_000,
        last_message: {
            text: "Can you help me tomorrow?",
            at: NOW - 600_000,
            origin: "client",
            author_name: "Ana Paula Ribeiro",
        },
    },
    {
        id: "conv_2",
        org_id: ORG,
        agent_id: "ag_leo",
        channel: "site",
        status: "transferred",
        external_peer: null,
        client_name: "Carlos Menezes",
        agent_name: "Leo Quotes",
        summary: "Quote",
        target_department_id: "dep_comercial",
        assignee_id: null,
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 300_000,
        transferred_at: NOW - 300_000,
        last_message_at: NOW - 300_000,
        last_message: {
            text: "How much is it?",
            at: NOW - 300_000,
            origin: "client",
            author_name: "Carlos Menezes",
        },
    },
    {
        id: "conv_3",
        org_id: ORG,
        agent_id: "ag_bia",
        channel: "site",
        status: "transferred",
        external_peer: null,
        client_name: "Juliana Prado",
        agent_name: "Bia Support",
        summary: "Question",
        target_department_id: "dep_recepcao",
        assignee_id: null,
        version: 1,
        created_at: NOW - 7_200_000,
        updated_at: NOW - 240_000,
        transferred_at: NOW - 240_000,
        last_message_at: NOW - 240_000,
        last_message: {
            text: "How does it work?",
            at: NOW - 240_000,
            origin: "client",
            author_name: "Juliana Prado",
        },
    },
];

const OPERATION = {
    queue: {
        count: 3,
        oldest_waiting_at: NOW - 18 * 60_000,
        department_id: "dep_recepcao",
        department_name: "Reception",
    },
    ai: { count: 7, by_agent: [{ agent_id: "ag_bia", name: "Bia Support", count: 7 }] },
    team: { count: 2, mine: 1 },
    channels: {
        connected: 2,
        total: 2,
        online: true,
        items: [
            { channel: "whatsapp", connected: true, online: true },
            { channel: "site", connected: true, online: true },
        ],
    },
    generated_at: NOW,
};

const GROUP = {
    id: "kg_1",
    org_id: ORG,
    name: "Policies",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

const PRODUCT = {
    id: "pr_1",
    org_id: ORG,
    name: "Consultation",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

const THREAD = {
    id: "thr_1",
    title: "Reception",
    status: "open",
    conversation_id: "conv_1",
    created_at: NOW - 3_600_000,
    updated_at: NOW - 100_000,
    version: 1,
};

const TRAY = [
    {
        id: "tray_1",
        thread_id: THREAD.id,
        turn_id: "turn_1",
        kind: "ui",
        affordance_id: "save",
        summary: "Enables the Saturday greeting and adjusts the queue.",
        diff: '~ greeting "Hi" = "Hello"',
        risk: "R1",
        destructive: false,
        state: "pending",
        payload: {},
        error: null,
        created_at: NOW - 100_000,
        updated_at: NOW - 100_000,
        applied_at: null,
        version: 1,
    },
    {
        id: "tray_2",
        thread_id: THREAD.id,
        turn_id: "turn_1",
        kind: "ui",
        affordance_id: "delete",
        summary: "Removes the old queue.",
        diff: null,
        risk: "R2",
        destructive: true,
        state: "applied",
        payload: {},
        error: null,
        created_at: NOW - 90_000,
        updated_at: NOW - 90_000,
        applied_at: NOW - 80_000,
        version: 1,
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

function json(body, status = 200) {
    return {
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    };
}

function eventStream(frames) {
    return {
        status: 200,
        headers: { "content-type": "text/event-stream" },
        body: frames
            .map((frame) => `event: ${frame.event}\ndata: ${JSON.stringify(frame.data)}\n\n`)
            .join(""),
    };
}

function streamFor() {
    return eventStream([
        {
            event: "message.start",
            data: {
                thread_id: THREAD.id,
                turn_id: "turn_1",
                message_id: "msg_1",
            },
        },
        {
            event: "message.text",
            data: { delta: "Three conversations are waiting for a reply in Reception." },
        },
        {
            event: "message.end",
            data: {
                turn_id: "turn_1",
                state: "done",
                reason: null,
                resources: [
                    {
                        kind: "conversation",
                        ref: "conv_1",
                        title: "Ana Paula Ribeiro",
                        subtitle: "WhatsApp · Reception",
                        meta: "18 min",
                        urgent: true,
                    },
                    {
                        kind: "conversation",
                        ref: "conv_2",
                        title: "Carlos Menezes",
                        subtitle: "Site · Sales",
                        meta: "9 min",
                        urgent: false,
                    },
                ],
            },
        },
    ]);
}

function orgData(org) {
    if (org === EMPTY_ORG) {
        return {
            org: ORGS[1],
            agents: [],
            groups: [],
            products: [],
            conversations: [],
            departments: [],
            integrations: {},
            tests: {},
        };
    }
    return {
        org: ORGS[0],
        agents: AGENTS,
        groups: [GROUP],
        products: [PRODUCT],
        conversations: CONVERSATIONS,
        departments: DEPARTMENTS,
        integrations: INTEGRATIONS,
        tests: TESTS,
    };
}

async function routeRequest(route) {
    const url = new URL(route.request().url());
    const requestPath = url.pathname;
    const method = route.request().method();
    const match = requestPath.match(/^\/admin\/v1\/orgs\/([^/]+)(\/.*)?$/);
    if (requestPath === "/admin/v1/ui-config") return route.fulfill(json(UI_CONFIG));
    if (requestPath === "/healthz") return route.fulfill(json({ status: "ok", version: "proof" }));
    if (requestPath === "/admin/v1/orgs") {
        return route.fulfill(json({ items: ORGS.map((org) => ({ ...org, agents_active_count: 2 })) }));
    }
    if (match) {
        const org = decodeURIComponent(match[1]);
        const rest = match[2] ?? "";
        const data = orgData(org);
        if (rest === "" && method === "GET") return route.fulfill(json(data.org));
        if (rest === "/agents") return route.fulfill(json({ items: data.agents }));
        if (rest === "/knowledge") {
            return route.fulfill(json({ items: data.groups, next_cursor: null }));
        }
        if (rest === "/products") return route.fulfill(json({ items: data.products }));
        if (rest === "/conversations") {
            return route.fulfill(
                json({
                    items: data.conversations,
                    next_cursor: null,
                    counts: { all: data.conversations.length, queue: 3, mine: 0, ai: 0, unread: 3 },
                }),
            );
        }
        if (rest === "/conversations/department-counts") {
            return route.fulfill(json({ departments: [] }));
        }
        if (rest === "/departments") return route.fulfill(json({ items: data.departments }));
        if (rest === "/department-invites") return route.fulfill(json({ invites: [] }));
        if (rest === "/operation") return route.fulfill(json(OPERATION));
        if (rest === "/events") return route.fulfill({ status: 204, body: "" });
        if (rest === "/assistant/threads" && method === "GET") {
            return route.fulfill(json({ items: [THREAD], next_cursor: null }));
        }
        if (rest === `/assistant/threads/${THREAD.id}/tray`) {
            return route.fulfill(json({ items: TRAY, next_cursor: null }));
        }
        if (rest === `/assistant/threads/${THREAD.id}/messages` && method === "POST") {
            return route.fulfill(streamFor());
        }
        const agentMatch = rest.match(/^\/agents\/([^/]+)\/(.+)$/);
        if (agentMatch) {
            const agent = decodeURIComponent(agentMatch[1]);
            const tail = agentMatch[2];
            if (tail === "integrations") {
                return route.fulfill(json({ items: data.integrations[agent] ?? [], next_cursor: null }));
            }
            if (tail === "test-chat") {
                return route.fulfill(json({ items: data.tests[agent] ?? [], next_cursor: null }));
            }
            if (tail === "instructions/current") {
                return route.fulfill(json({ code: "not_found", message: "none" }, 404));
            }
        }
    }
    if (requestPath.startsWith("/admin/") || requestPath.startsWith("/v1/")) {
        return route.fulfill(json({ items: [], next_cursor: null }));
    }
    return route.continue();
}

function normalizeColor(value) {
    const text = value.trim();
    if (text === "" || text === "transparent") return "rgba(0, 0, 0, 0)";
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
            { selector: spec.selector, property: spec.property },
        );
        values[spec.name] = value === null ? null : normalizeColor(value);
    }
    return values;
}

async function measureHover(page, specs) {
    const values = {};
    for (const spec of specs) {
        await page.hover(spec.selector);
        await page.waitForTimeout(40);
        const value = await page.evaluate(
            ({ selector, property }) => {
                const element = document.querySelector(selector);
                if (element === null) return null;
                return getComputedStyle(element)[property] ?? null;
            },
            { selector: spec.selector, property: spec.property },
        );
        values[spec.name] = value === null ? null : normalizeColor(value);
        await page.mouse.move(1, 1);
    }
    return values;
}

const homeSurface = (prefix) => [
    { name: `${prefix}-bg`, selector: ".poph-app", property: "backgroundColor", role: "bg" },
    {
        name: `${prefix}-rail`,
        selector: ".poph-navrail",
        property: "backgroundColor",
        role: "surface-panel",
    },
    {
        name: `${prefix}-rail-search`,
        selector: ".poph-navrail__search .poph-gsearch",
        property: "backgroundColor",
        role: "surface-panel-field",
    },
    {
        name: `${prefix}-rail-active`,
        selector: ".poph-navrail__item--active",
        property: "backgroundColor",
        role: "surface-panel-active",
    },
    {
        name: `${prefix}-card-agent`,
        selector: ".poph-hm-agent",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-card-activity`,
        selector: ".poph-hm-activity",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-card-tip`,
        selector: ".poph-hm-tip",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-card-help`,
        selector: ".poph-hm-help__card",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-tile-help`,
        selector: ".poph-hm-help__icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-tile-activity`,
        selector: ".poph-hm-activity__icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-control-avatar`,
        selector: ".poph-hm-agent__avatar",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-text-primary`,
        selector: ".poph-hm__title",
        property: "color",
        role: "text-primary",
    },
    {
        name: `${prefix}-text-secondary`,
        selector: ".poph-hm__date-weekday",
        property: "color",
        role: "text-secondary",
    },
    {
        name: `${prefix}-text-muted`,
        selector: ".poph-hm__description",
        property: "color",
        role: "text-muted",
    },
    {
        name: `${prefix}-text-muted-card`,
        selector: ".poph-hm-agent__role",
        property: "color",
        role: "text-muted-card",
    },
    {
        name: `${prefix}-text-muted-card-metric`,
        selector: ".poph-hm-metric:nth-child(2) .poph-hm-metric__suffix",
        property: "color",
        role: "text-muted-card",
    },
    {
        name: `${prefix}-success-card`,
        selector: ".poph-hm-metric__status--online",
        property: "color",
        role: "success-text-card",
    },
    {
        name: `${prefix}-line`,
        selector: ".poph-hm-agent__footer",
        property: "borderTopColor",
        role: "line",
    },
    {
        name: `${prefix}-accent-ink`,
        selector: ".poph-hm-section-head__link",
        property: "color",
        role: "accent-ink",
    },
];

const homeHover = (prefix) => [
    {
        name: `${prefix}-hover-card`,
        selector: ".poph-hm-help__card",
        property: "backgroundColor",
        role: "hover",
    },
    {
        name: `${prefix}-rail-hover`,
        selector: ".poph-navrail__item:not(.poph-navrail__item--active)",
        property: "backgroundColor",
        role: "rail-hover",
    },
];

const emptySurface = (prefix) => [
    { name: `${prefix}-bg`, selector: ".poph-app", property: "backgroundColor", role: "bg" },
    {
        name: `${prefix}-rail`,
        selector: ".poph-navrail",
        property: "backgroundColor",
        role: "surface-panel",
    },
    {
        name: `${prefix}-card-steps`,
        selector: ".poph-hm-steps",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-card-activity`,
        selector: ".poph-hm-activity",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-tile-slot`,
        selector: ".poph-hm-assistant-slot__icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-tile-empty`,
        selector: ".poph-hm-activity__empty-icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-control-action`,
        selector: ".poph-hm-assistant-slot__action",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-line`,
        selector: ".poph-hm-steps__list",
        property: "borderTopColor",
        role: "line",
    },
    {
        name: `${prefix}-text-primary`,
        selector: ".poph-hm-section-head__title",
        property: "color",
        role: "text-primary",
    },
    {
        name: `${prefix}-text-muted`,
        selector: ".poph-hm__description",
        property: "color",
        role: "text-muted",
    },
    {
        name: `${prefix}-text-muted-card`,
        selector: ".poph-hm-activity__empty-body",
        property: "color",
        role: "text-muted-card",
    },
];

const collapsedSurface = (prefix) => [
    {
        name: `${prefix}-rail`,
        selector: ".poph-navrail",
        property: "backgroundColor",
        role: "surface-panel",
    },
    {
        name: `${prefix}-rail-active`,
        selector: ".poph-navrail__item--active",
        property: "backgroundColor",
        role: "surface-panel-active",
    },
    {
        name: `${prefix}-bg`,
        selector: ".poph-app",
        property: "backgroundColor",
        role: "bg",
    },
    {
        name: `${prefix}-line`,
        selector: ".poph-navrail__foot",
        property: "borderTopColor",
        role: "line",
    },
];

const assistantSurface = (prefix) => [
    {
        name: `${prefix}-panel`,
        selector: ".poph-app__assistant",
        property: "backgroundColor",
        role: "surface-panel",
    },
    {
        name: `${prefix}-bubble`,
        selector: ".poph-assistant__bubble",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-resources`,
        selector: ".poph-assistant__resources",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-composer`,
        selector: ".poph-assistant__composer",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-tray`,
        selector: ".poph-assistant__tray",
        property: "backgroundColor",
        role: "surface-card",
    },
    {
        name: `${prefix}-chip`,
        selector: ".poph-assistant__chip",
        property: "backgroundColor",
        role: "surface-panel-chip",
    },
    {
        name: `${prefix}-tile-meta`,
        selector: ".poph-assistant__resource-meta:not(.poph-assistant__resource-meta--urgent)",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-muted-card`,
        selector: ".poph-assistant__resource-subtitle",
        property: "color",
        role: "text-muted-card",
    },
    {
        name: `${prefix}-muted-card-risk`,
        selector: ".poph-assistant__tray-risk",
        property: "color",
        role: "text-muted-card",
    },
    {
        name: `${prefix}-success-card`,
        selector: ".poph-assistant__tray-applied",
        property: "color",
        role: "success-text-card",
    },
    {
        name: `${prefix}-danger`,
        selector: ".poph-assistant__tray-destructive",
        property: "color",
        role: "danger",
    },
    {
        name: `${prefix}-line`,
        selector: ".poph-assistant__composer",
        property: "borderTopColor",
        role: "line",
    },
    {
        name: `${prefix}-text-primary`,
        selector: ".poph-assistant__name",
        property: "color",
        role: "text-primary",
    },
    {
        name: `${prefix}-text-secondary`,
        selector: ".poph-assistant__answer",
        property: "color",
        role: "text-secondary",
    },
    {
        name: `${prefix}-text-muted`,
        selector: ".poph-assistant__message-meta",
        property: "color",
        role: "text-muted",
    },
];

const topbarSurface = (prefix) => [
    {
        name: `${prefix}-topbar`,
        selector: ".poph-topbar-app",
        property: "backgroundColor",
        role: "surface-panel",
    },
    {
        name: `${prefix}-topbar-line`,
        selector: ".poph-topbar-app__divider",
        property: "backgroundColor",
        role: "line",
    },
    {
        name: `${prefix}-topbar-primary`,
        selector: ".poph-topbar-app__mark",
        property: "color",
        role: "text-primary",
    },
    {
        name: `${prefix}-topbar-secondary`,
        selector: ".poph-topbar-app__org-name",
        property: "color",
        role: "text-secondary",
    },
    {
        name: `${prefix}-topbar-muted`,
        selector: ".poph-topbar-app__org",
        property: "color",
        role: "text-muted",
    },
];

async function openPage(browser, theme, rail = "expanded") {
    const context = await browser.newContext({
        viewport: { width: 1920, height: 1080 },
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme, orgs, rail }) => {
            localStorage.setItem("poph-console.theme", theme);
            localStorage.setItem("poph-console.rail", rail);
            localStorage.setItem("poph-console.locale", "en-US");
            sessionStorage.setItem(
                "poph-console.sessao",
                JSON.stringify({
                    token: "pophg_proof",
                    scope: "global",
                    orgs,
                    kind: "token",
                    role: null,
                    level: "admin",
                    user: null,
                }),
            );
        },
        { theme, orgs: ORGS, rail },
    );
    const page = await context.newPage();
    await page.clock.setFixedTime(new Date(NOW));
    await page.route("**/*", routeRequest);
    return { context, page };
}

async function stabilize(page) {
    await page.addStyleTag({
        content:
            "*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important}",
    });
}

async function captureHome(browser, theme, empty) {
    const { context, page } = await openPage(browser, theme);
    const org = empty ? EMPTY_ORG : ORG;
    await page.goto(`${BASE_URL}/orgs/${org}`, { waitUntil: "networkidle" });
    await page.waitForSelector(empty ? ".poph-hm-assistant-slot" : ".poph-hm-agent", {
        timeout: 20_000,
    });
    await stabilize(page);
    const prefix = empty ? "empty" : "home";
    const specs = empty ? emptySurface(prefix) : homeSurface(prefix);
    const values = await measure(page, specs);
    if (!empty) Object.assign(values, await measureHover(page, homeHover(prefix)));
    const shot = await page.screenshot({ path: path.join(OUT, `${theme}-${empty ? "home-empty" : "home-operational"}.png`) });
    await context.close();
    return { values, shot };
}

async function captureCollapsed(browser, theme) {
    const { context, page } = await openPage(browser, theme, "collapsed");
    await page.goto(`${BASE_URL}/orgs/${ORG}`, { waitUntil: "networkidle" });
    await page.waitForSelector(".poph-navrail--collapsed", { timeout: 20_000 });
    await stabilize(page);
    const values = await measure(page, collapsedSurface("rail"));
    const shot = await page.screenshot({ path: path.join(OUT, `${theme}-rail-collapsed.png`) });
    await context.close();
    return { values, shot };
}

async function captureAssistant(browser, theme) {
    const { context, page } = await openPage(browser, theme);
    await page.goto(`${BASE_URL}/orgs/${ORG}`, { waitUntil: "networkidle" });
    await page.waitForSelector(".poph-hm-agent", { timeout: 20_000 });
    await page.locator(".poph-navrail__bot").click();
    await page.waitForSelector(".poph-assistant__composer", { timeout: 10_000 });
    await page.waitForSelector(".poph-assistant__field:not([disabled])", { timeout: 10_000 });
    await page.fill(".poph-assistant__field", "Which conversations are waiting for a reply?");
    await page.locator("form.poph-assistant__composer button[type=submit]").click();
    await page.waitForSelector(".poph-assistant__resources", { timeout: 10_000 });
    await page.waitForTimeout(250);
    await page.locator(".poph-assistant__tray-review").click();
    await page.waitForSelector(".poph-assistant__tray-item", { timeout: 10_000 });
    await stabilize(page);
    const values = await measure(page, assistantSurface("assistant"));
    const shot = await page.screenshot({ path: path.join(OUT, `${theme}-assistant-open.png`) });
    await context.close();
    return { values, shot };
}

async function captureTopbar(browser, theme) {
    const { context, page } = await openPage(browser, theme);
    await page.goto(`${BASE_URL}/empresas`, { waitUntil: "networkidle" });
    await page.waitForSelector(".poph-topbar-app", { timeout: 20_000 });
    await stabilize(page);
    const values = await measure(page, topbarSurface("topbar"));
    const shot = await page.screenshot({ path: path.join(OUT, `${theme}-topbar.png`) });
    await context.close();
    return { values, shot };
}

const args = process.argv.slice(2);
const getArg = (name, fallback) => {
    const index = args.indexOf(`--${name}`);
    return index === -1 ? fallback : (args[index + 1] ?? fallback);
};
const OUT = path.resolve(getArg("out", "claro-v2-proof"));
const THEMES = getArg("themes", "light,dark").split(",");
const BASELINE = args.includes("--baseline");
const COMPARE = getArg("compare", "");
const BASE_URL = getArg("base-url", "http://127.0.0.1:5199");

async function main() {
    await mkdir(OUT, { recursive: true });
    const browser = await chromium.launch({
        executablePath: CHROME,
        headless: true,
        args: ["--force-device-scale-factor=1"],
    });
    const capture = {};
    for (const theme of THEMES) {
        capture[theme] = {};
        capture[theme]["home-operational"] = await captureHome(browser, theme, false);
        capture[theme]["home-empty"] = await captureHome(browser, theme, true);
        capture[theme]["rail-collapsed"] = await captureCollapsed(browser, theme);
        capture[theme]["assistant-open"] = await captureAssistant(browser, theme);
        capture[theme]["topbar"] = await captureTopbar(browser, theme);
    }
    await browser.close();

    const summary = { generated_at: new Date().toISOString(), base_url: BASE_URL, themes: {}, light: [], dark: [] };
    for (const theme of THEMES) {
        const styles = {};
        for (const [view, result] of Object.entries(capture[theme])) {
            styles[view] = result.values;
            if (theme === "light" && !BASELINE) {
                for (const [name, value] of Object.entries(result.values)) {
                    const spec = [...homeSurface("home"), ...homeHover("home"), ...emptySurface("empty"), ...collapsedSurface("rail"), ...assistantSurface("assistant"), ...topbarSurface("topbar")].find((item) => item.name === name);
                    if (spec === undefined) continue;
                    const expected = LIGHT[spec.role];
                    summary.light.push({
                        view,
                        name,
                        role: spec.role,
                        expected,
                        measured: value,
                        ok: expected === value,
                    });
                }
            }
            if (theme === "dark") {
                summary.dark.push({
                    view,
                    sha256: createHash("sha256").update(result.shot).digest("hex"),
                    styles: result.values,
                });
            }
        }
        await writeFile(path.join(OUT, `${theme}-styles.json`), `${JSON.stringify(styles, null, 2)}\n`);
        const metadata = {};
        for (const [view, result] of Object.entries(capture[theme])) {
            metadata[view] = {
                png: `${theme}-${view}.png`,
                sha256: createHash("sha256").update(result.shot).digest("hex"),
            };
        }
        await writeFile(path.join(OUT, `${theme}-screenshots.json`), `${JSON.stringify(metadata, null, 2)}\n`);
        summary.themes[theme] = theme === "light" && !BASELINE ? summary.light.every((row) => row.ok) : true;
    }
    await writeFile(path.join(OUT, "summary.json"), `${JSON.stringify(summary, null, 2)}\n`);

    if (COMPARE !== "") {
        const baseline = JSON.parse(await readFile(path.join(COMPARE, "dark-styles.json"), "utf8"));
        const candidate = JSON.parse(await readFile(path.join(OUT, "dark-styles.json"), "utf8"));
        const differences = [];
        for (const view of Object.keys(baseline)) {
            for (const [name, value] of Object.entries(baseline[view])) {
                const measured = candidate[view]?.[name] ?? null;
                if (measured !== value) differences.push({ view, name, base: value, candidate: measured });
            }
        }
        const baseMeta = JSON.parse(await readFile(path.join(COMPARE, "dark-screenshots.json"), "utf8"));
        const candidateMeta = JSON.parse(await readFile(path.join(OUT, "dark-screenshots.json"), "utf8"));
        const screenshots = [];
        for (const view of Object.keys(baseMeta)) {
            const same = baseMeta[view].sha256 === candidateMeta[view]?.sha256;
            screenshots.push({ view, same, base: baseMeta[view].sha256, candidate: candidateMeta[view]?.sha256 ?? null });
        }
        summary.dark_compare = { style_differences: differences, screenshots };
        await writeFile(path.join(OUT, "dark-compare.json"), `${JSON.stringify(summary.dark_compare, null, 2)}\n`);
        console.log(`dark style differences: ${differences.length}`);
        for (const difference of differences) {
            console.log(`  ${difference.view} ${difference.name}: ${difference.base} -> ${difference.candidate}`);
        }
        for (const shot of screenshots) {
            console.log(`dark screenshot ${shot.view}: ${shot.same ? "identical" : "different"}`);
        }
    }

    if (THEMES.includes("light") && !BASELINE) {
        const failed = summary.light.filter((row) => !row.ok);
        console.log(`light checks: ${summary.light.length}, failures: ${failed.length}`);
        for (const row of failed) {
            console.log(`  ${row.view} ${row.name} (${row.role}): expected ${row.expected}, measured ${row.measured}`);
        }
        if (failed.length > 0) process.exitCode = 1;
    }
    console.log(`evidence written to ${OUT}`);
}

await main();
