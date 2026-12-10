import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, "../..");
const ORG = "org_claro";
const EMPTY_ORG = "org_claro_empty";
const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);
const THEME_KEY = "poph-console.theme";
const SESSION_KEY = "poph-console.sessao";

const LIGHT = {    bg: "rgb(206, 213, 220)",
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
    line: "rgb(169, 179, 190)",
    hover: "rgb(187, 195, 204)",
    "surface-hover": "rgb(187, 195, 204)",
    "accent-ink": "rgb(110, 72, 6)",
    "rail-hover": "rgb(187, 195, 204)",
    danger: "rgb(166, 29, 29)",
    success: "rgb(31, 122, 74)",
};

const DARK_BG = "rgb(21, 23, 25)";
const WHITE_LABEL = { accent: "rgb(255, 136, 0)", surface: "rgb(16, 16, 16)" };

const ROLE_ALIASES = {
    panel: "surface-panel",
    card: "surface-card",
    tile: "surface-card-tile",
    control: "surface-card-control",
    field: "surface-panel-field",
    active: "surface-panel-active",
    chip: "surface-panel-chip",
    "muted-card": "text-muted-card",
    "success-card": "success-text-card",
    hover: "surface-hover",
};

const CLARO_ALIASES = [
    "surface-panel",
    "surface-card",
    "surface-card-tile",
    "surface-card-control",
    "surface-panel-field",
    "surface-panel-active",
    "surface-panel-chip",
    "text-muted-card",
    "success-text-card",
];

const PREEXISTING_ROLES = [
    "bg",
    "text-primary",
    "text-secondary",
    "text-muted",
    "line",
    "surface-hover",
    "accent-ink",
    "rail-hover",
    "danger",
];

const SUPPLEMENTAL_ROLES = ["success"];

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

const HEALTH = {
    status: "ok",
    version: "1.4.0",
    uptime_seconds: 93_600,
    databases: { harness: 2, rag: 1 },
};

const METRICS = [
    "poph_turn_queue 2",
    "poph_output_queue 0",
    "poph_conversations_active 7",
    "poph_agents_loaded 2",
    "poph_process_memory_bytes 268435456",
    "poph_harness_db_bytes 1048576",
    "poph_rag_db_bytes 524288",
    "poph_calls_llm_total 42",
    "poph_errors_llm_total 0",
    "poph_calls_jev_total 9",
    "poph_errors_jev_total 0",
    "poph_calls_evolution_total 12",
    "poph_errors_evolution_total 1",
    "poph_tokens_total 1320",
].join("\n");

const TEST_HISTORY = {
    conversation: TESTS.ag_bia[0],
    messages: [
        {
            id: "tm_1",
            conversation_id: "tc_bia",
            direction: "in",
            role: "client",
            text: "Can you help me tomorrow?",
            attachments: [],
            turn_id: null,
            created_at: NOW - 180_000,
        },
        {
            id: "tm_2",
            conversation_id: "tc_bia",
            direction: "out",
            role: "agent",
            text: "Sure. Which time works for you?",
            attachments: [],
            turn_id: "turn_1",
            created_at: NOW - 120_000,
        },
    ],
    turns: [],
};

const UI_CONFIG = {    product_name: "POP Harness",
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

let activeUiConfig = UI_CONFIG;

function json(body, status = 200) {
    return {
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    };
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
    if (requestPath === "/admin/v1/ui-config") return route.fulfill(json(activeUiConfig));
    if (requestPath === "/healthz") return route.fulfill(json(HEALTH));
    if (requestPath === "/metrics") {
        return route.fulfill({ status: 200, contentType: "text/plain", body: METRICS });
    }
    if (requestPath === "/v1/auth/refresh") {
        return route.fulfill(
            json({
                access_token: "pophg_proof",
                token_type: "bearer",
                expires_in: 3600,
                user: null,
            }),
        );
    }
    if (requestPath === "/admin/v1/orgs") {
        return route.fulfill(
            json({ items: ORGS.map((org) => ({ ...org, agents_active_count: 2 })) }),
        );
    }
    const match = requestPath.match(/^\/admin\/v1\/orgs\/([^/]+)(\/.*)?$/);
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
        if (rest === "/categories") return route.fulfill(json({ items: [] }));
        if (rest === "/conversations") {
            return route.fulfill(
                json({
                    items: data.conversations,
                    next_cursor: null,
                    counts: {
                        all: data.conversations.length,
                        queue: 3,
                        mine: 0,
                        ai: 0,
                        unread: 3,
                    },
                }),
            );
        }
        if (rest === "/conversations/department-counts") {
            return route.fulfill(json({ departments: [] }));
        }
        if (rest === "/departments") return route.fulfill(json({ items: data.departments }));
        if (rest === "/department-invites") return route.fulfill(json({ invites: [] }));
        if (rest === "/members") return route.fulfill(json({ items: [] }));
        if (rest === "/operation") return route.fulfill(json(OPERATION));
        if (rest === "/events") return route.fulfill({ status: 204, body: "" });
        if (rest === "/internal-conversations") {
            return route.fulfill(json({ items: [], next_cursor: null }));
        }
        const conversationMatch = rest.match(/^\/conversations\/([^/]+)(\/.*)?$/);
        if (conversationMatch) {
            const id = decodeURIComponent(conversationMatch[1]);
            const tail = conversationMatch[2] ?? "";
            const found = data.conversations.find((item) => item.id === id) ?? data.conversations[0];
            if (found === undefined) return route.fulfill(json({ items: [], next_cursor: null }));
            if (tail === "" && method === "GET") return route.fulfill(json(found));
            if (tail === "/messages" && method === "GET") {
                return route.fulfill(json({ items: [], next_cursor: null }));
            }
            if (tail === "/turns") return route.fulfill(json({ items: [], next_cursor: null }));
            if (tail === "/read" && method === "POST") {
                return route.fulfill(
                    json({
                        conversation_id: found.id,
                        actor_id: "user_ana",
                        last_read_message_id: null,
                        updated_at: NOW,
                    }),
                );
            }
        }
        if (rest === "/matrix") {
            return route.fulfill(
                json({
                    enabled: false,
                    connected: null,
                    org_id: org,
                    backlog: { messages: 0, oldest_seconds: 0 },
                    pending_failures: 0,
                    last_failure: null,
                    enabled_at: null,
                    updated_at: NOW,
                }),
            );
        }
        if (rest === "/matrix/spaces") {
            return route.fulfill(json({ items: [] }));
        }
        const singleAgent = rest.match(/^\/agents\/([^/]+)$/);
        if (singleAgent && method === "GET") {
            const agent = data.agents.find((item) => item.id === singleAgent[1]);
            if (agent) return route.fulfill(json(agent));
        }
        const agentMatch = rest.match(/^\/agents\/([^/]+)\/(.+)$/);
        if (agentMatch) {            const agent = decodeURIComponent(agentMatch[1]);
            const tail = agentMatch[2];
            if (tail === "integrations") {
                return route.fulfill(
                    json({ items: data.integrations[agent] ?? [], next_cursor: null }),
                );
            }
            if (tail === "test-chat") {
                return route.fulfill(json({ items: data.tests[agent] ?? [], next_cursor: null }));
            }
            if (tail.startsWith("test-chat/")) {
                return route.fulfill(json(TEST_HISTORY));
            }
            if (tail === "instructions/current") {
                return route.fulfill(json({ code: "not_found", message: "none" }, 404));
            }
            if (tail === "files") {
                return route.fulfill(json({ items: [], next_cursor: null }));
            }
        }
    }
    if (requestPath.startsWith("/admin/") || requestPath.startsWith("/v1/")) {
        return route.fulfill(json({ items: [], next_cursor: null }));
    }
    return route.continue();
}

const WAVES = [
    { group: "home", script: "claro-v2-proof.mjs" },
    { group: "inbox", script: "claro-v2-proof-inbox.mjs" },
    { group: "agents", script: "claro-v2-proof-agents.mjs" },
    { group: "admin", script: "claro-v2-proof-admin.mjs" },
];

const VARIANTS = [
    {
        id: "inicio",
        route: "/orgs/:orgId/inicio",
        context: "default org",
        views: ["home-operational", "home-empty", "rail-collapsed", "assistant-open"],
        states: ["operational", "empty", "hover", "collapsed rail", "assistant panel"],
    },
    {
        id: "inbox",
        route: "/orgs/:orgId/inbox",
        context: "default org",
        views: ["inbox-list", "inbox-list-empty", "mobile-inbox-list"],
        states: ["list", "empty", "loading", "denied", "reconnecting", "filter overlay", "narrow 390x844"],
    },
    {
        id: "inbox-conversation",
        route: "/orgs/:orgId/inbox/:conversationId",
        context: "default org",
        views: [
            "inbox-conversation",
            "inbox-conversation-mine",
            "inbox-conversation-empty",
            "inbox-conversation-loading",
            "inbox-assign",
            "mobile-inbox-conversation",
        ],
        states: ["selection", "empty thread", "loading", "assignment overlay", "narrow 390x844"],
    },
    {
        id: "inbox-internal",
        route: "/orgs/:orgId/inbox/internal",
        context: "default org",
        views: ["internal-list", "internal-participants"],
        states: ["list", "participants overlay"],
    },
    {
        id: "inbox-internal-conversation",
        route: "/orgs/:orgId/inbox/internal/:conversationId",
        context: "default org",
        views: ["internal-conversation", "mobile-internal-conversation"],
        states: ["selection", "thread", "narrow 390x844"],
    },
    {
        id: "agents",
        route: "/orgs/:orgId/agents",
        context: "default org",
        views: ["agents-list", "agents-empty"],
        states: ["list", "empty", "hover"],
    },
    {
        id: "agents-new",
        route: "/orgs/:orgId/agents/new",
        context: "write",
        views: ["agent-new-1", "agent-new-2", "agent-new-3", "agent-new-4"],
        states: ["wizard step 1", "wizard step 2", "wizard step 3", "wizard step 4"],
    },
    {
        id: "agent-instructions",
        route: "/orgs/:orgId/agents/:agentId/instructions",
        context: "write",
        views: ["agent-instructions"],
        states: ["default"],
    },
    {
        id: "agent-knowledge-base",
        route: "/orgs/:orgId/agents/:agentId/knowledge-base",
        context: "write",
        views: ["agent-knowledge"],
        states: ["default", "hover"],
    },
    {
        id: "agent-service",
        route: "/orgs/:orgId/agents/:agentId/atendimento",
        context: "write",
        views: ["agent-service"],
        states: ["default"],
    },
    {
        id: "agent-files",
        route: "/orgs/:orgId/agents/:agentId/files",
        context: "write",
        views: ["agent-files"],
        states: ["default"],
    },
    {
        id: "agent-test-chat",
        route: "/orgs/:orgId/agents/:agentId/test-chat",
        context: "write",
        views: ["agent-test", "agent-test-empty"],
        states: ["messages", "empty", "hover"],
    },
    {
        id: "agent-advanced",
        route: "/orgs/:orgId/agents/:agentId/avancado",
        context: "write",
        views: ["agent-advanced"],
        states: ["default"],
    },
    {
        id: "knowledge",
        route: "/orgs/:orgId/knowledge",
        context: "default org",
        views: ["knowledge", "knowledge-table", "knowledge-empty"],
        states: ["detail", "table", "empty", "hover"],
    },
    {
        id: "products",
        route: "/orgs/:orgId/products",
        context: "default org",
        views: ["catalog-products", "catalog-products-empty"],
        states: ["list", "empty", "hover"],
    },
    {
        id: "product-categories",
        route: "/orgs/:orgId/products/categories",
        context: "default org",
        views: ["catalog-categories", "catalog-categories-empty"],
        states: ["list", "empty"],
    },
    {
        id: "company-data",
        route: "/orgs/:orgId/empresa/dados",
        context: "org admin",
        views: ["company-data"],
        states: ["default"],
    },
    {
        id: "company-ai",
        route: "/orgs/:orgId/empresa/ia",
        context: "org admin",
        views: ["company-ai"],
        states: ["default"],
    },
    {
        id: "company-access",
        route: "/orgs/:orgId/empresa/acesso",
        context: "org admin",
        views: ["company-access"],
        states: ["list"],
    },
    {
        id: "company-backup",
        route: "/orgs/:orgId/empresa/backup",
        context: "org admin",
        views: ["company-backup"],
        states: ["default"],
    },
    {
        id: "companies",
        route: "/empresas",
        context: "global admin",
        views: ["companies", "topbar"],
        states: ["list", "global topbar"],
    },
    {
        id: "team",
        route: "/orgs/:orgId/equipe",
        context: "org member",
        views: ["team"],
        states: ["list"],
    },
    {
        id: "channels",
        route: "/orgs/:orgId/channels",
        context: "org member",
        views: ["channels"],
        states: ["list"],
    },
    {
        id: "whatsapp-connect",
        route: "/orgs/:orgId/channels/whatsapp/connect",
        context: "org member",
        views: ["whatsapp-connect", "whatsapp-qr"],
        states: ["wizard", "qr overlay"],
    },
    {
        id: "element",
        route: "/orgs/:orgId/channels/element",
        context: "org member",
        views: ["element"],
        states: ["table"],
    },
    {
        id: "help",
        route: "/orgs/:orgId/ajuda",
        context: "org member",
        views: ["help"],
        states: ["default"],
    },
    {
        id: "diagnostics",
        route: "/orgs/:orgId/diagnostico",
        context: "org admin",
        views: ["diagnostics"],
        states: ["checks"],
    },
    {
        id: "login",
        route: "/login",
        context: "anonymous",
        views: ["auth-login", "auth-login-mobile"],
        states: ["desktop", "narrow"],
        auth: true,
    },
    {
        id: "login-token",
        route: "/login/token",
        context: "anonymous",
        views: ["auth-token"],
        states: ["default"],
        auth: true,
    },
    {
        id: "signup",
        route: "/signup",
        context: "anonymous",
        views: ["auth-signup", "auth-signup-mobile"],
        states: ["desktop", "narrow"],
        auth: true,
    },
    {
        id: "password-forgot",
        route: "/password/forgot",
        context: "anonymous",
        views: ["auth-forgot"],
        states: ["default"],
        auth: true,
    },
    {
        id: "password-reset",
        route: "/password/reset?token=proof-token",
        context: "anonymous",
        views: ["auth-reset", "auth-reset-mobile"],
        states: ["desktop", "narrow"],
        auth: true,
    },
];

function parseArgs() {
    const args = process.argv.slice(2);
    const get = (name, fallback) => {
        const index = args.indexOf(`--${name}`);
        return index === -1 ? fallback : (args[index + 1] ?? fallback);
    };
    return {
        out: path.resolve(get("out", "claro-v2-proof-final")),
        baseUrl: get("base-url", "http://127.0.0.1:5199"),
        compare: get("compare", ""),
        label: get("label", ""),
        wavesOnly: args.includes("--waves-only"),
        proofOnly: args.includes("--proof-only"),
        only: (get("only", "") === "" ? null : get("only", "").split(",")),
    };
}

const ARGS = parseArgs();

async function loadJson(file) {
    return JSON.parse(await readFile(file, "utf8"));
}

function lightRows(group, dir) {
    const summary = JSON.parse(readFileSync(path.join(dir, "summary.json"), "utf8"));
    if (group === "inbox") {
        return (summary.light?.rows ?? []).map((row) => ({
            view: row.view,
            sample: row.sample ?? row.name,
            role: row.role,
            property: row.property ?? "backgroundColor",
            expected: row.expected ?? null,
            measured: row.measured ?? null,
            ok: row.ok ?? null,
        }));
    }
    return (summary.light ?? []).map((row) => ({
        view: row.view,
        sample: row.name ?? row.sample,
        role: row.role,
        property: row.property ?? "backgroundColor",
        expected: row.expected ?? null,
        measured: row.measured ?? null,
        ok: row.ok ?? null,
    }));
}

function canonicalRole(role) {
    return ROLE_ALIASES[role] ?? role;
}

function normalizeDarkStyles(json) {
    const out = {};
    for (const [view, samples] of Object.entries(json)) {
        out[view] = {};
        for (const [name, sample] of Object.entries(samples)) {
            out[view][name] =
                sample !== null && typeof sample === "object" && "value" in sample
                    ? sample.value
                    : sample;
        }
    }
    return out;
}

function paeth(left, up, upperLeft) {
    const estimate = left + up - upperLeft;
    const toLeft = Math.abs(estimate - left);
    const toUp = Math.abs(estimate - up);
    const toUpperLeft = Math.abs(estimate - upperLeft);
    if (toLeft <= toUp && toLeft <= toUpperLeft) return left;
    if (toUp <= toUpperLeft) return up;
    return upperLeft;
}

function decodePng(buffer) {
    let offset = 8;
    let width = 0;
    let height = 0;
    let bitDepth = 0;
    let colorType = 0;
    let interlace = 0;
    const parts = [];
    while (offset < buffer.length) {
        const length = buffer.readUInt32BE(offset);
        const type = buffer.toString("latin1", offset + 4, offset + 8);
        const data = buffer.subarray(offset + 8, offset + 8 + length);
        if (type === "IHDR") {
            width = data.readUInt32BE(0);
            height = data.readUInt32BE(4);
            bitDepth = data.readUInt8(8);
            colorType = data.readUInt8(9);
            interlace = data.readUInt8(12);
        } else if (type === "IDAT") {
            parts.push(data);
        } else if (type === "IEND") {
            break;
        }
        offset += length + 12;
    }
    if (bitDepth !== 8 || interlace !== 0) {
        throw new Error(`unsupported png: depth ${bitDepth}, interlace ${interlace}`);
    }
    const channels = { 0: 1, 2: 3, 4: 2, 6: 4 }[colorType];
    if (!channels) throw new Error(`unsupported png colour type ${colorType}`);
    const inflated = inflateSync(Buffer.concat(parts));
    const stride = width * channels;
    const raw = Buffer.alloc(height * stride);
    let source = 0;
    for (let row = 0; row < height; row += 1) {
        const filter = inflated[source];
        source += 1;
        const target = row * stride;
        for (let index = 0; index < stride; index += 1) {
            const value = inflated[source + index];
            const left = index >= channels ? raw[target + index - channels] : 0;
            const up = row > 0 ? raw[target - stride + index] : 0;
            const upperLeft =
                row > 0 && index >= channels ? raw[target - stride + index - channels] : 0;
            let decoded;
            if (filter === 0) decoded = value;
            else if (filter === 1) decoded = value + left;
            else if (filter === 2) decoded = value + up;
            else if (filter === 3) decoded = value + Math.floor((left + up) / 2);
            else if (filter === 4) decoded = value + paeth(left, up, upperLeft);
            else throw new Error(`unsupported png filter ${filter}`);
            raw[target + index] = decoded & 0xff;
        }
        source += stride;
    }
    return { width, height, raw };
}

async function pixelSha(file) {
    const buffer = await readFile(file);
    const { width, height, raw } = decodePng(buffer);
    return {
        width,
        height,
        sha256: createHash("sha256").update(raw).digest("hex"),
        file_sha256: createHash("sha256").update(buffer).digest("hex"),
    };
}

function gitValue(args) {
    const result = spawnSync("git", args, { cwd: REPO_ROOT, encoding: "utf8" });
    return result.status === 0 ? result.stdout.trim() : null;
}

function runWaves(outDir) {
    const waves = {};
    for (const wave of WAVES) {
        const target = path.join(outDir, "waves", wave.group);
        mkdirSyncCompat(target);
        const script = path.join(SCRIPT_DIR, wave.script);
        const started = Date.now();
        const result = spawnSync(
            process.execPath,
            [script, "--out", target, "--themes", "light,dark", "--base-url", ARGS.baseUrl],
            { cwd: REPO_ROOT, encoding: "utf8", timeout: 45 * 60 * 1000, maxBuffer: 64 * 1024 * 1024 },
        );
        const duration = Date.now() - started;
        const log = `$ node console/scripts/${wave.script} --out ${target} --themes light,dark --base-url ${ARGS.baseUrl}\n\n${result.stdout ?? ""}${result.stderr ?? ""}`;
        writeFileSyncCompat(path.join(outDir, "logs", `${wave.group}.log`), log);
        waves[wave.group] = {
            script: `console/scripts/${wave.script}`,
            exit_code: result.status,
            duration_ms: duration,
            log: `logs/${wave.group}.log`,
        };
        process.stdout.write(
            `wave ${wave.group}: exit ${result.status} in ${(duration / 1000).toFixed(1)}s\n`,
        );
    }
    return waves;
}

function mkdirSyncCompat(dir) {
    mkdirSync(dir, { recursive: true });
}

function writeFileSyncCompat(file, data) {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, data);
}

function variantViews(views) {
    return new Set(views);
}

function buildMatrix(groupRows) {
    const rows = [];
    for (const variant of VARIANTS) {
        const views = variantViews(variant.views);
        for (const row of groupRows) {
            if (!views.has(row.view)) continue;
            rows.push({
                variant: variant.id,
                route: variant.route,
                context: variant.context,
                states: variant.states,
                view: row.view,
                sample: row.sample,
                role: canonicalRole(row.role),
                source_role: row.role,
                property: row.property,
                expected: row.expected,
                measured: row.measured,
                ok: row.expected === null ? null : row.ok,
            });
        }
    }
    return rows;
}

function summarizeVariants(rows) {
    return VARIANTS.map((variant) => {
        const own = rows.filter((row) => row.variant === variant.id);
        const checked = own.filter((row) => row.expected !== null);
        const failures = checked.filter((row) => row.ok === false);
        const roles = [...new Set(checked.map((row) => row.role))].sort();
        return {
            id: variant.id,
            route: variant.route,
            context: variant.context,
            states: variant.states,
            views: variant.views,
            roles,
            checks: checked.length,
            failures: failures.length,
            ok: checked.length > 0 && failures.length === 0,
            missing: checked.length === 0,
        };
    });
}

function aliasInventory(rows) {
    const all = [...CLARO_ALIASES, ...PREEXISTING_ROLES, ...SUPPLEMENTAL_ROLES];
    return all.map((role) => {
        const own = rows.filter((row) => row.role === role && row.expected !== null);
        const failures = own.filter((row) => row.ok === false);
        return {
            role,
            kind: CLARO_ALIASES.includes(role)
                ? "claro-v2-alias"
                : SUPPLEMENTAL_ROLES.includes(role)
                  ? "supplemental"
                  : "pre-existing",
            expected: LIGHT[role] ?? null,
            samples: own.length,
            views: [...new Set(own.map((row) => row.view))].sort(),
            failures: failures.length,
            ok: own.length > 0 && failures.length === 0,
            justified: own.length === 0,
            justification:
                own.length === 0
                    ? "Not sampled by a captured view; the role keeps its pre-existing mapping and is outside the Claro V2 contract."
                    : null,
        };
    });
}

function markdownMatrix(variants) {
    const lines = [
        "| # | Variant | Route | Context | States exercised | Roles (expected = measured) | Checks | Result |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ];
    variants.forEach((variant, index) => {
        const roles = variant.roles
            .map((role) => {
                const rgb = LIGHT[role];
                return rgb === undefined
                    ? role
                    : `${role} = ${rgb.replace("rgb(", "").replace(")", "")}`;
            })
            .join("; ");
        lines.push(
            `| ${index + 1} | ${variant.id} | \`${variant.route}\` | ${variant.context} | ${variant.states.join(", ")} | ${roles || "none"} | ${variant.checks} | ${variant.ok ? "pass" : "FAIL"} |`,
        );
    });
    return `${lines.join("\n")}\n`;
}

function markdownDetail(rows) {
    const lines = [
        "| Variant | View | Sample | Role | Expected | Measured | OK |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ];
    for (const row of rows) {
        lines.push(
            `| ${row.variant} | ${row.view} | ${row.sample} | ${row.role} | ${row.expected ?? "unchanged"} | ${row.measured ?? "missing"} | ${row.ok === null ? "n/a" : row.ok ? "yes" : "NO"} |`,
        );
    }
    return `${lines.join("\n")}\n`;
}

function markdownAliases(inventory) {
    const lines = [
        "| Role | Kind | Expected | Samples | Views | OK | Justification |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ];
    for (const row of inventory) {
        lines.push(
            `| ${row.role} | ${row.kind} | ${row.expected ?? "n/a"} | ${row.samples} | ${row.views.join(", ")} | ${row.ok ? "yes" : row.justified ? "no (justified)" : "NO"} | ${row.justification ?? ""} |`,
        );
    }
    return `${lines.join("\n")}\n`;
}

async function openSessionPage(browser, { theme, viewport, rail = "expanded" }) {
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme, session, rail }) => {
            if (localStorage.getItem("poph-console.proof-seeded") !== "1") {
                if (theme === null) localStorage.removeItem("poph-console.theme");
                else localStorage.setItem("poph-console.theme", theme);
                localStorage.setItem("poph-console.rail", rail);
                localStorage.setItem("poph-console.proof-seeded", "1");
            }
            localStorage.setItem("poph-console.locale", "en-US");
            sessionStorage.setItem("poph-console.sessao", JSON.stringify(session));
        },
        {
            theme,
            rail,
            session: {
                token: "pophg_proof",
                scope: "global",
                orgs: ORGS,
                kind: "token",
                role: null,
                level: "admin",
                user: null,
            },
        },
    );
    const page = await context.newPage();
    await page.clock.setFixedTime(new Date(NOW));
    await page.route("**/*", routeRequest);
    return { context, page };
}

async function openAnonymousPage(browser, { theme, viewport }) {
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme }) => {
            if (localStorage.getItem("poph-console.proof-seeded") !== "1") {
                if (theme === null) localStorage.removeItem("poph-console.theme");
                else localStorage.setItem("poph-console.theme", theme);
                localStorage.setItem("poph-console.proof-seeded", "1");
            }
            localStorage.setItem("poph-console.locale", "en-US");
        },
        { theme },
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
    await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(
            Array.from(document.images).map((image) =>
                image.complete
                    ? Promise.resolve()
                    : new Promise((resolve) => {
                          image.addEventListener("load", resolve, { once: true });
                          image.addEventListener("error", resolve, { once: true });
                      }),
            ),
        );
    });
    await page.waitForTimeout(200);
}

async function documentState(page, selector) {
    return page.evaluate((selected) => {
        const root = document.querySelector(selected);
        const style = root === null ? null : getComputedStyle(root);
        return {
            background: style?.backgroundColor ?? null,
            theme: document.documentElement.getAttribute("data-theme"),
            colorScheme:
                document.documentElement.style.colorScheme ||
                getComputedStyle(document.documentElement).colorScheme,
            storedTheme: localStorage.getItem("poph-console.theme"),
            scrollWidth: document.documentElement.scrollWidth,
            clientWidth: document.documentElement.clientWidth,
            innerWidth: window.innerWidth,
        };
    }, selector);
}

function check(name, expected, measured) {
    return { name, expected, measured, ok: expected === measured };
}

async function themeProof(browser, outDir) {
    const dir = path.join(outDir, "theme");
    mkdirSyncCompat(dir);
    const checks = [];
    activeUiConfig = UI_CONFIG;

    const first = await openSessionPage(browser, {
        theme: null,
        viewport: { width: 1920, height: 1080 },
    });
    await first.page.goto(`${ARGS.baseUrl}/orgs/${ORG}/inicio`, { waitUntil: "networkidle" });
    await first.page.waitForSelector(".poph-hm-agent", { timeout: 20_000 });
    await stabilize(first.page);
    const dark = await documentState(first.page, ".poph-app");
    checks.push(check("default.dark.theme", "dark", dark.theme));
    checks.push(check("default.dark.color-scheme", "dark", dark.colorScheme));
    checks.push(check("default.dark.stored-theme", null, dark.storedTheme));
    checks.push(check("default.dark.background", DARK_BG, dark.background));
    await first.page.screenshot({ path: path.join(dir, "theme-default-dark.png") });

    await first.page.locator(".poph-rail-account, .poph-account").first().click();
    await first.page.locator(".sofa-menu__item", { hasText: "Switch to Light" }).first().click();
    await first.page.waitForTimeout(250);
    const light = await documentState(first.page, ".poph-app");
    checks.push(check("switch.light.theme", "light", light.theme));
    checks.push(check("switch.light.color-scheme", "light", light.colorScheme));
    checks.push(check("switch.light.stored-theme", "light", light.storedTheme));
    checks.push(check("switch.light.background", LIGHT.bg, light.background));
    await first.page.screenshot({ path: path.join(dir, "theme-switched-light.png") });

    await first.page.reload({ waitUntil: "networkidle" });
    await first.page.waitForSelector(".poph-hm-agent", { timeout: 20_000 });
    await stabilize(first.page);
    const reloaded = await documentState(first.page, ".poph-app");
    checks.push(check("reload.light.theme", "light", reloaded.theme));
    checks.push(check("reload.light.color-scheme", "light", reloaded.colorScheme));
    checks.push(check("reload.light.stored-theme", "light", reloaded.storedTheme));
    checks.push(check("reload.light.background", LIGHT.bg, reloaded.background));
    await first.page.screenshot({ path: path.join(dir, "theme-reloaded-light.png") });

    await first.page.locator(".poph-rail-account, .poph-account").first().click();
    await first.page.locator(".sofa-menu__item", { hasText: "Switch to Dark" }).first().click();
    await first.page.waitForTimeout(250);
    const back = await documentState(first.page, ".poph-app");
    checks.push(check("switch.dark.theme", "dark", back.theme));
    checks.push(check("switch.dark.color-scheme", "dark", back.colorScheme));
    checks.push(check("switch.dark.stored-theme", "dark", back.storedTheme));
    await first.page.screenshot({ path: path.join(dir, "theme-switched-back-dark.png") });
    await first.context.close();

    activeUiConfig = {
        ...UI_CONFIG,
        theme: { accent: WHITE_LABEL.accent, surface: WHITE_LABEL.surface },
    };
    const branded = await openSessionPage(browser, {
        theme: "light",
        viewport: { width: 1920, height: 1080 },
    });
    await branded.page.goto(`${ARGS.baseUrl}/orgs/${ORG}/inicio`, { waitUntil: "networkidle" });
    await branded.page.waitForSelector(".poph-hm-agent", { timeout: 20_000 });
    await branded.page.waitForFunction(
        (expected) =>
            document.documentElement.style.getPropertyValue("--pop-accent") === expected,
        WHITE_LABEL.accent,
        { timeout: 10_000 },
    );
    await stabilize(branded.page);
    const override = await branded.page.evaluate(() => {
        const style = document.documentElement.style;
        return {
            popAccent: style.getPropertyValue("--pop-accent"),
            pophAccent: style.getPropertyValue("--poph-accent"),
            popSurface: style.getPropertyValue("--pop-surface"),
            pophSurface: style.getPropertyValue("--poph-surface"),
            theme: document.documentElement.getAttribute("data-theme"),
        };
    });
    checks.push(check("white-label.pop-accent", WHITE_LABEL.accent, override.popAccent));
    checks.push(check("white-label.poph-accent", WHITE_LABEL.accent, override.pophAccent));
    checks.push(check("white-label.pop-surface", WHITE_LABEL.surface, override.popSurface));
    checks.push(check("white-label.poph-surface", WHITE_LABEL.surface, override.pophSurface));
    checks.push(check("white-label.data-theme-preserved", "light", override.theme));
    await branded.page.screenshot({ path: path.join(dir, "theme-white-label.png") });
    await branded.context.close();

    activeUiConfig = UI_CONFIG;
    const failures = checks.filter((row) => !row.ok);
    return {
        source: "GET /admin/v1/ui-config",
        white_label_configuration: {
            path: "GET /admin/v1/ui-config",
            theme: { accent: WHITE_LABEL.accent, surface: WHITE_LABEL.surface },
            effect:
                "Each theme entry sets --pop-<name> and --poph-<name> on the document root without changing data-theme.",
        },
        checks,
        failures: failures.length,
        ok: failures.length === 0,
    };
}

async function narrowProof(browser, outDir) {
    const dir = path.join(outDir, "narrow");
    mkdirSyncCompat(dir);
    activeUiConfig = UI_CONFIG;
    const rows = [];
    for (const variant of VARIANTS) {
        if (ARGS.only !== null && !ARGS.only.includes(variant.id)) continue;
        const open = variant.auth ? openAnonymousPage : openSessionPage;
        const { context, page } = await open(browser, {
            theme: "light",
            viewport: { width: 390, height: 844 },
        });
        const selector = variant.auth ? ".poph-auth" : ".poph-app";
        const route = variant.route
            .replace(":orgId", ORG)
            .replace(":agentId", "ag_bia")
            .replace(":conversationId", "conv_1");
        try {
            await page.goto(`${ARGS.baseUrl}${route}`, {
                waitUntil: "load",
                timeout: 30_000,
            });
            await page.waitForSelector(selector, { timeout: 20_000 });
            await stabilize(page);
            const state = await documentState(page, selector);
            await page.screenshot({ path: path.join(dir, `${variant.id}.png`) });
            const rootFound = await page.evaluate(
                (selected) => document.querySelector(selected) !== null,
                selector,
            );
            rows.push({
                variant: variant.id,
                route: variant.route,
                context: variant.context,
                selector,
                expected: LIGHT.bg,
                measured: state.background,
                ok: state.background === LIGHT.bg,
                root_found: rootFound,
                theme: state.theme,
                colorScheme: state.colorScheme,
                horizontal_overflow: state.scrollWidth > state.clientWidth + 1,
                scroll_width: state.scrollWidth,
                client_width: state.clientWidth,
            });
        } catch (error) {
            rows.push({
                variant: variant.id,
                route: variant.route,
                context: variant.context,
                selector,
                expected: LIGHT.bg,
                measured: null,
                ok: false,
                error: error instanceof Error ? error.message : String(error),
                horizontal_overflow: null,
            });
        } finally {
            await context.close();
        }
        process.stdout.write(`narrow ${variant.id}: ${rows[rows.length - 1].ok ? "ok" : "FAIL"}\n`);
    }
    const failures = rows.filter((row) => !row.ok);
    return {
        viewport: "390x844",
        rows,
        failures: failures.length,
        horizontal_overflow: rows.filter((row) => row.horizontal_overflow === true).length,
        ok: failures.length === 0,
    };
}

async function listDarkShots(dir) {
    const files = (await readdir(dir)).filter(
        (file) => file.startsWith("dark-") && file.endsWith(".png"),
    );
    return files.sort();
}

async function compareDark(baseDir, candidateDir) {
    const groups = WAVES.map((wave) => wave.group);
    const styleDifferences = [];
    const screenshots = [];
    for (const group of groups) {
        const baseStyles = normalizeDarkStyles(
            await loadJson(path.join(baseDir, "waves", group, "dark-styles.json")),
        );
        const candidateStyles = normalizeDarkStyles(
            await loadJson(path.join(candidateDir, "waves", group, "dark-styles.json")),
        );
        const views = new Set([
            ...Object.keys(baseStyles),
            ...Object.keys(candidateStyles),
        ]);
        for (const view of [...views].sort()) {
            const baseSamples = baseStyles[view] ?? {};
            const candidateSamples = candidateStyles[view] ?? {};
            const names = new Set([
                ...Object.keys(baseSamples),
                ...Object.keys(candidateSamples),
            ]);
            for (const name of [...names].sort()) {
                const base = baseSamples[name] ?? null;
                const candidate = candidateSamples[name] ?? null;
                if (base !== candidate) {
                    styleDifferences.push({ group, view, name, base, candidate });
                }
            }
        }
        const baseShots = await listDarkShots(path.join(baseDir, "waves", group));
        const candidateShots = await listDarkShots(path.join(candidateDir, "waves", group));
        const files = new Set([...baseShots, ...candidateShots]);
        for (const file of [...files].sort()) {
            const basePixels =
                baseShots.includes(file)
                    ? await pixelSha(path.join(baseDir, "waves", group, file))
                    : null;
            const candidatePixels =
                candidateShots.includes(file)
                    ? await pixelSha(path.join(candidateDir, "waves", group, file))
                    : null;
            screenshots.push({
                group,
                file,
                same:
                    basePixels !== null &&
                    candidatePixels !== null &&
                    basePixels.sha256 === candidatePixels.sha256,
                base: basePixels?.sha256 ?? null,
                candidate: candidatePixels?.sha256 ?? null,
                width: basePixels?.width ?? candidatePixels?.width ?? null,
                height: basePixels?.height ?? candidatePixels?.height ?? null,
            });
        }
    }
    const differentScreenshots = screenshots.filter((row) => !row.same);
    return {
        style_differences: styleDifferences,
        screenshots,
        style_ok: styleDifferences.length === 0,
        screenshots_ok: differentScreenshots.length === 0,
        ok: styleDifferences.length === 0 && differentScreenshots.length === 0,
    };
}

async function main() {
    const outDir = ARGS.out;
    mkdirSyncCompat(path.join(outDir, "logs"));
    mkdirSyncCompat(path.join(outDir, "theme"));
    mkdirSyncCompat(path.join(outDir, "narrow"));

    const startedAt = new Date().toISOString();
    const gitHead = gitValue(["rev-parse", "HEAD"]);
    const gitStatus = gitValue(["status", "--porcelain"]);

    let waves = {};
    if (!ARGS.proofOnly) {
        waves = runWaves(outDir);
    } else {
        for (const wave of WAVES) {
            waves[wave.group] = { script: `console/scripts/${wave.script}`, skipped: true };
        }
    }

    const groupRows = [];
    const waveFailures = [];
    for (const wave of WAVES) {
        const dir = path.join(outDir, "waves", wave.group);
        try {
            const rows = lightRows(wave.group, dir);
            groupRows.push(...rows);
        } catch (error) {
            waveFailures.push({
                group: wave.group,
                error: error instanceof Error ? error.message : String(error),
            });
        }
    }

    const matrixRows = buildMatrix(groupRows);
    const variants = summarizeVariants(matrixRows);
    const inventory = aliasInventory(matrixRows);
    const matrixFailures = matrixRows.filter((row) => row.ok === false);
    const missingVariants = variants.filter((variant) => variant.missing);
    const lightOk =
        waveFailures.length === 0 &&
        matrixFailures.length === 0 &&
        missingVariants.length === 0;
    const aliasesOk = inventory
        .filter((row) => !SUPPLEMENTAL_ROLES.includes(row.role))
        .every((row) => row.ok);

    await writeFile(
        path.join(outDir, "matrix.json"),
        `${JSON.stringify(
            {
                task: "CLARO-05",
                contract: LIGHT,
                generated_at: startedAt,
                variants,
                rows: matrixRows,
                summary: {
                    variants: variants.length,
                    checks: matrixRows.length,
                    failures: matrixFailures.length,
                    missing_variants: missingVariants.map((variant) => variant.id),
                    ok: lightOk,
                },
            },
            null,
            2,
        )}\n`,
    );
    await writeFile(path.join(outDir, "matrix.md"), markdownMatrix(variants));
    await writeFile(path.join(outDir, "matrix-detail.md"), markdownDetail(matrixRows));
    await writeFile(
        path.join(outDir, "alias-inventory.json"),
        `${JSON.stringify(
            {
                contract: LIGHT,
                claros: CLARO_ALIASES,
                preexisting: PREEXISTING_ROLES,
                supplemental: SUPPLEMENTAL_ROLES,
                inventory,
                ok: inventory
                    .filter((row) => !SUPPLEMENTAL_ROLES.includes(row.role))
                    .every((row) => row.ok),
            },
            null,
            2,
        )}\n`,
    );
    await writeFile(path.join(outDir, "alias-inventory.md"), markdownAliases(inventory));

    let dark = null;
    let theme = null;
    let narrow = null;
    if (!ARGS.wavesOnly) {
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
        theme = await themeProof(browser, outDir);
        narrow = await narrowProof(browser, outDir);
        await browser.close();
    }

    if (ARGS.compare !== "") {
        dark = await compareDark(path.resolve(ARGS.compare), outDir);
        await writeFile(
            path.join(outDir, "dark-compare.json"),
            `${JSON.stringify(dark, null, 2)}\n`,
        );
        process.stdout.write(
            `dark styles: ${dark.style_differences.length} differences; dark screenshots: ${dark.screenshots.filter((row) => !row.same).length}/${dark.screenshots.length} different\n`,
        );
    }

    const summary = {
        task: "CLARO-05",
        label: ARGS.label,
        generated_at: startedAt,
        base_url: ARGS.baseUrl,
        git: { head: gitHead, status: gitStatus },
        waves,
        wave_failures: waveFailures,
        light: {
            variants: variants.length,
            checks: matrixRows.length,
            failures: matrixFailures.length,
            missing_variants: missingVariants.map((variant) => variant.id),
            ok: lightOk,
        },
        aliases: {
            total: inventory.length,
            unproved: inventory
                .filter(
                    (row) =>
                        !SUPPLEMENTAL_ROLES.includes(row.role) && !row.ok,
                )
                .map((row) => row.role),
            justified: inventory.filter((row) => row.justified).map((row) => row.role),
            ok: aliasesOk,
        },
        theme,
        narrow,
        dark,
        ok:
            lightOk &&
            aliasesOk &&
            (theme === null || theme.ok) &&
            (narrow === null || narrow.ok) &&
            (dark === null || dark.ok),
    };
    await writeFile(path.join(outDir, "summary.json"), `${JSON.stringify(summary, null, 2)}\n`);

    process.stdout.write(
        `light: ${variants.length} variants, ${matrixRows.length} checks, ${matrixFailures.length} failures, ${missingVariants.length} missing\n`,
    );
    for (const variant of variants.filter((row) => !row.ok)) {
        process.stdout.write(
            `  variant ${variant.id}: checks ${variant.checks}, failures ${variant.failures}${variant.missing ? ", no checks" : ""}\n`,
        );
    }
    for (const row of matrixFailures) {
        process.stdout.write(
            `  ${row.variant} ${row.view} ${row.sample} (${row.role}): expected ${row.expected}, measured ${row.measured}\n`,
        );
    }
    for (const row of waveFailures) {
        process.stdout.write(`  wave ${row.group}: ${row.error}\n`);
    }
    if (theme !== null) {
        process.stdout.write(`theme: ${theme.checks.length} checks, ${theme.failures} failures\n`);
        for (const row of theme.checks.filter((entry) => !entry.ok)) {
            process.stdout.write(
                `  theme ${row.name}: expected ${row.expected}, measured ${row.measured}\n`,
            );
        }
    }
    if (narrow !== null) {
        process.stdout.write(
            `narrow: ${narrow.rows.length} variants, ${narrow.failures} failures, ${narrow.horizontal_overflow} horizontal overflows\n`,
        );
        for (const row of narrow.rows.filter((entry) => !entry.ok)) {
            process.stdout.write(
                `  narrow ${row.variant}: expected ${row.expected}, measured ${row.measured}${row.error ? ` (${row.error})` : ""}\n`,
            );
        }
    }
    process.stdout.write(`evidence written to ${outDir}\n`);
    if (!summary.ok) process.exitCode = 1;
}

await main();
