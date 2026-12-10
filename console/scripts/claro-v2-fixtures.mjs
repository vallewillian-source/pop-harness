export const CHROME = "/opt/google/chrome/chrome";
export const ORG = "org_claro";
export const EMPTY_ORG = "org_claro_empty";
export const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);
export const THEME_KEY = "poph-console.theme";
export const SESSION_KEY = "poph-console.sessao";

const LIGHT = {    bg: "rgb(206, 213, 220)",
    "surface-panel": "rgb(206, 213, 220)",
    "surface-card": "rgb(194, 202, 210)",
    "surface-card-tile": "rgb(206, 213, 220)",
    "surface-card-control": "rgb(221, 226, 231)",
    "surface-panel-field": "rgb(194, 202, 210)",
    "surface-panel-active": "rgb(194, 202, 210)",
    "surface-panel-chip": "rgb(221, 226, 231)",
    "text-muted-card": "rgb(67, 74, 82)",
    "success-text-card": "rgb(13, 84, 48)",
    "text-primary": "rgb(14, 17, 20)",
    "text-secondary": "rgb(43, 49, 56)",
    "text-muted": "rgb(76, 84, 93)",
    line: "rgb(169, 179, 190)",
    hover: "rgb(187, 195, 204)",
    "surface-hover": "rgb(187, 195, 204)",
    "accent-ink": "rgb(110, 72, 6)",
    "rail-hover": "rgb(209, 215, 221)",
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

export const ORGS = [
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

export const AGENTS = [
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

export const DEPARTMENTS = [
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

export const INTEGRATIONS = {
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

export const TESTS = {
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

export const CONVERSATIONS = [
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

export const INTERNAL_CONVERSATION = {
    id: "conv_internal",
    org_id: ORG,
    channel: "internal",
    title: "Reception shift",
    type: "group",
    created_by: "user:user_ana",
    participants: [
        {
            actor_id: "user:user_ana",
            role: "creator",
            added_at: NOW - 3_600_000,
            display_name: "Ana Paula",
        },
        {
            actor_id: "user:user_leo",
            role: "member",
            added_at: NOW - 3_000_000,
            display_name: "Leo Quotes",
        },
    ],
    created_at: NOW - 3_600_000,
    updated_at: NOW - 600_000,
    last_message_at: NOW - 600_000,
    last_message: {
        id: "im_1",
        author_id: "user:user_ana",
        author_name: "Ana Paula",
        text: "Can you cover the shift?",
        created_at: NOW - 600_000,
    },
    unread: 0,
    event_seq: 1,
};

export const INTERNAL_MESSAGES = [
    {
        id: "im_1",
        org_id: ORG,
        conversation_id: "conv_internal",
        channel: "internal",
        author_id: "user:user_ana",
        author_name: "Ana Paula",
        text: "Can you cover the shift?",
        attachments: [],
        created_at: NOW - 600_000,
    },
    {
        id: "im_2",
        org_id: ORG,
        conversation_id: "conv_internal",
        channel: "internal",
        author_id: "user:user_leo",
        author_name: "Leo Quotes",
        text: "Yes, I will take it.",
        attachments: [],
        created_at: NOW - 540_000,
    },
];

export const OPERATION = {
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

export const GROUP = {
    id: "kg_1",
    org_id: ORG,
    name: "Policies",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

export const PRODUCT = {
    id: "pr_1",
    org_id: ORG,
    name: "Consultation",
    description: "Standard consultation",
    slug: "consultation",
    aliases: ["consulta"],
    price_text: "R$ 250,00",
    price_cents: 25000,
    unit: "per visit",
    includes: "Doctor and room",
    excludes: "Exams",
    conditions: "",
    tags: ["core"],
    category_id: "cat_1",
    status: "active",
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

export const CATEGORIES = [
    {
        id: "cat_1",
        org_id: ORG,
        name: "Consultations",
        description: "",
        status: "active",
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    },
    {
        id: "cat_2",
        org_id: ORG,
        name: "Exams",
        description: "",
        status: "active",
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    },
];

export const PRODUCTS = [
    PRODUCT,
    {
        id: "pr_2",
        org_id: ORG,
        name: "Blood test",
        description: "Complete blood count",
        slug: "blood-test",
        aliases: [],
        price_text: "R$ 90,00",
        price_cents: 9000,
        unit: "",
        includes: "",
        excludes: "",
        conditions: "",
        tags: [],
        category_id: "cat_2",
        status: "active",
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 7_200_000,
    },
];

export const THREAD = {
    id: "thr_1",
    title: "Reception",
    status: "open",
    conversation_id: "conv_1",
    created_at: NOW - 3_600_000,
    updated_at: NOW - 100_000,
    version: 1,
};

export const TRAY = [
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
            data: { thread_id: THREAD.id, turn_id: "turn_1", message_id: "msg_1" },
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

export const HEALTH = {
    status: "ok",
    version: "1.4.0",
    uptime_seconds: 93_600,
    databases: { harness: 2, rag: 1 },
};

export const METRICS = [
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

export const TEST_HISTORY = {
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

export const UI_CONFIG = {    product_name: "POP Harness",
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

export let activeUiConfig = UI_CONFIG;

export let integrationOverrides = {};

export function setIntegrations(map) {
    integrationOverrides = map;
}

export function json(body, status = 200) {
    return {
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    };
}

export function orgData(org) {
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
        products: PRODUCTS,
        conversations: CONVERSATIONS,
        departments: DEPARTMENTS,
        integrations: INTEGRATIONS,
        tests: TESTS,
    };
}

export async function routeRequest(route) {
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
        if (rest === "/categories") {
            return route.fulfill(json({ items: org === EMPTY_ORG ? [] : CATEGORIES }));
        }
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
        if (rest === "/events") return undefined;
        if (rest === "/assistant/threads" && method === "GET") {
            return route.fulfill(json({ items: [THREAD], next_cursor: null }));
        }
        if (rest === `/assistant/threads/${THREAD.id}/tray`) {
            return route.fulfill(json({ items: TRAY, next_cursor: null }));
        }
        if (rest === `/assistant/threads/${THREAD.id}/messages` && method === "POST") {
            return route.fulfill(streamFor());
        }
        const groupMatch = rest.match(/^\/knowledge\/([^/]+)(\/items)?$/);
        if (groupMatch) {
            if (groupMatch[2] === "/items") {
                return route.fulfill(json({ items: [], next_cursor: null }));
            }
            return route.fulfill(json(GROUP));
        }
        if (rest === "/internal-conversations") {
            return route.fulfill(
                json({ items: org === EMPTY_ORG ? [] : [INTERNAL_CONVERSATION], next_cursor: null }),
            );
        }
        const internalMatch = rest.match(/^\/internal-conversations\/([^/]+)(\/.*)?$/);
        if (internalMatch) {
            const tail = internalMatch[2] ?? "";
            if (tail === "" && method === "GET") {
                return route.fulfill(json(INTERNAL_CONVERSATION));
            }
            if (tail === "/messages" && method === "GET") {
                return route.fulfill(json({ items: INTERNAL_MESSAGES, next_cursor: null }));
            }
            if (tail === "/messages" && method === "POST") {
                return route.fulfill(json(INTERNAL_MESSAGES[1]));
            }
            if (tail === "/read" && method === "POST") {
                return route.fulfill(
                    json({
                        conversation_id: INTERNAL_CONVERSATION.id,
                        actor_id: "user:user_ana",
                        last_read_message_id: "im_2",
                        updated_at: NOW,
                    }),
                );
            }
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
                    json({
                        items: integrationOverrides[agent] ?? data.integrations[agent] ?? [],
                        next_cursor: null,
                    }),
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


export const VARIANTS = [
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



export async function openSessionPage(browser, { theme, viewport, rail = "expanded" }) {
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

export async function openAnonymousPage(browser, { theme, viewport }) {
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

export async function stabilize(page) {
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


export function setUiConfig(config) {
    activeUiConfig = config;
}
