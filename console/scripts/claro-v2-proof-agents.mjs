import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { inflateSync } from "node:zlib";
import path from "node:path";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const ORG = "org_claro";
const EMPTY_ORG = "org_claro_empty";
const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);
const WIDE = { width: 1920, height: 1080 };
const NARROW = { width: 390, height: 844 };

const LIGHT = {
    "bg": "rgb(206, 213, 220)",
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
    "line": "rgb(169, 179, 190)",
    "hover": "rgb(187, 195, 204)",
    "accent-ink": "rgb(110, 72, 6)",
    "rail-hover": "rgb(209, 215, 221)",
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
];

const GROUPS = [
    {
        id: "kg_1",
        org_id: ORG,
        name: "Policies",
        description: "How the clinic answers policy questions",
        status: "active",
        version: 1,
        agents: ["ag_bia"],
        created_at: NOW - 86_400_000,
        updated_at: NOW - 3_600_000,
    },
    {
        id: "kg_2",
        org_id: ORG,
        name: "Prices",
        description: "Price table",
        status: "active",
        version: 1,
        agents: [],
        created_at: NOW - 86_400_000,
        updated_at: NOW - 7_200_000,
    },
    {
        id: "kg_3",
        org_id: ORG,
        name: "Hours",
        description: "Opening hours",
        status: "active",
        version: 1,
        agents: ["ag_bia"],
        created_at: NOW - 86_400_000,
        updated_at: NOW - 10_800_000,
    },
];

const ITEMS = {
    kg_1: [
        {
            id: "ki_1",
            org_id: ORG,
            group_id: "kg_1",
            title: "Cancellation",
            content: "Appointments can be cancelled up to 24 hours in advance.",
            tags: ["policy"],
            position: 0,
            status: "active",
            version: 1,
            created_at: NOW - 86_400_000,
            updated_at: NOW - 3_600_000,
        },
        {
            id: "ki_2",
            org_id: ORG,
            group_id: "kg_1",
            title: "Opening hours",
            content: "Monday to Friday, 8am to 6pm.",
            tags: ["hours"],
            position: 1,
            status: "active",
            version: 1,
            created_at: NOW - 86_400_000,
            updated_at: NOW - 3_600_000,
        },
    ],
    kg_2: [],
    kg_3: [
        {
            id: "ki_3",
            org_id: ORG,
            group_id: "kg_3",
            title: "Holidays",
            content: "Closed on public holidays.",
            tags: ["hours"],
            position: 0,
            status: "active",
            version: 1,
            created_at: NOW - 86_400_000,
            updated_at: NOW - 10_800_000,
        },
    ],
};

const CATEGORIES = [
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

const PRODUCTS = [
    {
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
    },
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
    ag_leo: [],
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
            message_count: 2,
            created_at: NOW - 3_600_000,
            updated_at: NOW - 120_000,
            last_message_at: NOW - 120_000,
        },
        {
            id: "tc_bia2",
            org_id: ORG,
            agent_id: "ag_bia",
            channel: "web",
            status: "closed",
            summary: "Earlier thread",
            version: 1,
            message_count: 4,
            created_at: NOW - 172_800_000,
            updated_at: NOW - 172_000_000,
            last_message_at: NOW - 172_000_000,
        },
    ],
    ag_leo: [],
};

const FILES = {
    ag_bia: [
        {
            id: "fl_1",
            org_id: ORG,
            agent_id: "ag_bia",
            name: "product-guide.pdf",
            media_type: "application/pdf",
            size_bytes: 240_000,
            status: "ready",
            version: 1,
            created_at: NOW - 86_400_000,
            updated_at: NOW - 3_600_000,
        },
    ],
    ag_leo: [],
};

const INSTRUCTIONS = {
    agent_id: "ag_bia",
    org_id: ORG,
    structured: {
        identity: {
            name: "Bia Support",
            role: "Reception assistant",
            company: "Aurora Clinic",
            company_description: "A clinic in Sao Paulo",
        },
        principles: [
            { rule: "Never give a diagnosis.", fallback_action: "say_dont_know" },
            { rule: "Always confirm the appointment time.", fallback_action: "transfer" },
        ],
        scope: {
            does: "Answers questions and schedules appointments.",
            does_not: "Does not give medical advice.",
            handoff: { department_id: "dep_recepcao", reasons: [] },
        },
        flow_steps: [
            {
                name: "Greet",
                description: "Say hello and ask how you can help.",
                tools_used: [],
                auto_from_template: false,
            },
        ],
        tone: {
            language: "en",
            style: "friendly",
            emoji_policy: "moderate",
            format: "simple_lists",
            extra_restrictions: "",
        },
        tools: [
            {
                name: "consultar_base",
                enabled: true,
                when_to_use: "When the answer is in the knowledge base.",
            },
        ],
        extra_instructions: "",
    },
    markdown: "",
    derived_from_json: true,
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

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
    return { status, contentType: "application/json", body: JSON.stringify(body) };
}

function orgData(org) {
    if (org === EMPTY_ORG) {
        return {
            org: ORGS[1],
            agents: [],
            groups: [],
            products: [],
            categories: [],
            departments: [],
            integrations: {},
            tests: {},
            files: {},
            items: {},
        };
    }
    return {
        org: ORGS[0],
        agents: AGENTS,
        groups: GROUPS,
        products: PRODUCTS,
        categories: CATEGORIES,
        departments: DEPARTMENTS,
        integrations: INTEGRATIONS,
        tests: TESTS,
        files: FILES,
        items: ITEMS,
    };
}

async function routeRequest(route) {
    const url = new URL(route.request().url());
    const requestPath = url.pathname;
    const method = route.request().method();
    if (requestPath === "/admin/v1/ui-config") return route.fulfill(json(UI_CONFIG));
    if (requestPath === "/healthz") return route.fulfill(json({ status: "ok", version: "proof" }));
    if (requestPath === "/admin/v1/orgs") {
        return route.fulfill(
            json({
                items: ORGS.map((org) => ({
                    ...org,
                    agents_active_count: org.id === ORG ? 2 : 0,
                })),
            }),
        );
    }
    const match = requestPath.match(/^\/admin\/v1\/orgs\/([^/]+)(\/.*)?$/);
    if (match) {
        const org = decodeURIComponent(match[1]);
        const rest = match[2] ?? "";
        const data = orgData(org);
        if (rest === "" && method === "GET") return route.fulfill(json(data.org));
        if (rest === "/agents" && method === "GET") {
            return route.fulfill(json({ items: data.agents }));
        }
        if (rest === "/knowledge" && method === "GET") {
            return route.fulfill(json({ items: data.groups, next_cursor: null }));
        }
        if (rest.startsWith("/knowledge/")) {
            const tail = rest.slice("/knowledge/".length);
            const [groupId, ...after] = tail.split("/");
            const group = data.groups.find((item) => item.id === groupId);
            if (after.length === 0 && method === "GET") {
                return route.fulfill(json(group ?? data.groups[0] ?? {}));
            }
            if (after[0] === "items") {
                return route.fulfill(json({ items: data.items[groupId] ?? [], next_cursor: null }));
            }
        }
        if (rest === "/products" && method === "GET") {
            return route.fulfill(json({ items: data.products, next_cursor: null }));
        }
        const productMatch = rest.match(/^\/products\/([^/]+)$/);
        if (productMatch && method === "GET") {
            const product = data.products.find((item) => item.id === productMatch[1]);
            if (product) return route.fulfill(json(product));
        }
        if (rest === "/categories" && method === "GET") {
            return route.fulfill(json({ items: data.categories }));
        }
        if (rest === "/departments" && method === "GET") {
            return route.fulfill(json({ items: data.departments }));
        }
        if (rest === "/department-invites") return route.fulfill(json({ invites: [] }));
        if (rest === "/events") return route.fulfill({ status: 204, body: "" });
        if (rest === "/conversations") {
            return route.fulfill(
                json({
                    items: [],
                    next_cursor: null,
                    counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0 },
                }),
            );
        }
        if (rest === "/conversations/department-counts") {
            return route.fulfill(json({ departments: [] }));
        }
        const agentMatch = rest.match(/^\/agents\/([^/]+)\/(.+)$/);
        if (agentMatch) {
            const agent = decodeURIComponent(agentMatch[1]);
            const tail = agentMatch[2];
            if (tail === "integrations") {
                return route.fulfill(json({ items: data.integrations[agent] ?? [], next_cursor: null }));
            }
            if (tail === "test-chat" && method === "GET") {
                return route.fulfill(json({ items: data.tests[agent] ?? [], next_cursor: null }));
            }
            if (tail.startsWith("test-chat/")) {
                return route.fulfill(json(TEST_HISTORY));
            }
            if (tail === "files" && method === "GET") {
                return route.fulfill(json({ items: data.files[agent] ?? [], next_cursor: null }));
            }
            if (tail === "instructions/current") {
                return route.fulfill(json(INSTRUCTIONS));
            }
        }
        const single = rest.match(/^\/agents\/([^/]+)$/);
        if (single && method === "GET") {
            const agent = data.agents.find((item) => item.id === single[1]);
            if (agent) return route.fulfill(json(agent));
        }
    }
    if (requestPath.startsWith("/admin/") || requestPath.startsWith("/v1/")) {
        return route.fulfill(json({ items: [], next_cursor: null }));
    }
    return route.continue();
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
            const upperLeft = row > 0 && index >= channels ? raw[target - stride + index - channels] : 0;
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

function pixelSha256(buffer) {
    const { width, height, raw } = decodePng(buffer);
    return {
        width,
        height,
        sha256: createHash("sha256").update(raw).digest("hex"),
    };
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
        await page.waitForTimeout(60);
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
        await page.waitForTimeout(10);
    }
    return values;
}

const shell = (prefix) => [
    { name: `${prefix}-bg`, selector: ".poph-app", property: "backgroundColor", role: "bg" },
    { name: `${prefix}-rail`, selector: ".poph-navrail", property: "backgroundColor", role: "surface-panel" },
];

const listSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-table`, selector: ".poph-al-table", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-head`, selector: ".poph-al-grid__th", property: "backgroundColor", role: "surface-card-tile" },
    {
        name: `${prefix}-search`,
        selector: ".poph-al-search .sofa-search-field__box",
        property: "backgroundColor",
        role: "surface-panel-field",
    },
    { name: `${prefix}-filter`, selector: ".poph-al .sofa-filter-chip", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-action`, selector: ".poph-al-actions .poph-al-action", property: "backgroundColor", role: "surface-card-control" },
    {
        name: `${prefix}-avatar`,
        selector: ".poph-al-avatar .sofa-avatar__inner",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-type-chip`, selector: ".poph-al-grid .sofa-type-chip", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-muted-card`, selector: ".poph-al-table__footer", property: "color", role: "text-muted-card" },
    { name: `${prefix}-primary`, selector: ".poph-al-agent__name", property: "color", role: "text-primary" },
    { name: `${prefix}-secondary`, selector: ".poph-al-agent__role", property: "color", role: "text-secondary" },
];

const listHover = (prefix) => [
    { name: `${prefix}-row-hover`, selector: ".poph-al-grid__row", property: "backgroundColor", role: "hover" },
    { name: `${prefix}-filter-hover`, selector: ".poph-al .sofa-filter-chip", property: "backgroundColor", role: "hover" },
];

const listEmptySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-card-empty`, selector: ".poph-al-empty", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-tile-empty`,
        selector: ".poph-al-empty .sofa-state__icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-control-template`,
        selector: ".poph-al-template",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-muted-template`,
        selector: ".poph-al-template__description",
        property: "color",
        role: "text-muted-card",
    },
    { name: `${prefix}-primary-empty`, selector: ".poph-al-empty .sofa-state__title", property: "color", role: "text-primary" },
    {
        name: `${prefix}-secondary-empty`,
        selector: ".poph-al-empty .sofa-state__description",
        property: "color",
        role: "text-secondary",
    },
];

const wizardOneSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-stepper`, selector: ".poph-wz-stepper", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-badge`,
        selector: ".poph-wz-stepper__item:nth-child(2) .poph-wz-stepper__badge",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-card`, selector: ".poph-wz-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-input`, selector: ".poph-wz .sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-select`, selector: ".poph-wz .sofa-select", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-summary`, selector: ".poph-wz-summary", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-muted`, selector: ".poph-wz-avatar-row__hint", property: "color", role: "text-muted-card" },
    { name: `${prefix}-label`, selector: ".poph-wz .sofa-field__label", property: "color", role: "text-secondary" },
    {
        name: `${prefix}-muted-stepper`,
        selector: ".poph-wz-stepper__item:nth-child(2) .poph-wz-stepper__label",
        property: "color",
        role: "text-muted-card",
    },
];

const wizardTwoSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-tpl`, selector: ".poph-wz-tpl", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-tpl-muted`, selector: ".poph-wz-tpl__hint", property: "color", role: "text-muted-card" },
    { name: `${prefix}-tone`, selector: ".poph-wz-tone__chip", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-card`, selector: ".poph-wz-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-input`, selector: ".poph-wz .sofa-textarea", property: "backgroundColor", role: "surface-card-control" },
];

const wizardThreeSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-group`, selector: ".poph-wz-group", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-card`, selector: ".poph-wz-card", property: "backgroundColor", role: "surface-card" },
];

const wizardFourSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-review`, selector: ".poph-wz-review", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-review-muted`, selector: ".poph-wz-review__label", property: "color", role: "text-muted-card" },
    { name: `${prefix}-summary-muted`, selector: ".poph-wz-summary__title", property: "color", role: "text-muted-card" },
    { name: `${prefix}-divider`, selector: ".poph-wz-summary__divider", property: "backgroundColor", role: "line" },
    { name: `${prefix}-card`, selector: ".poph-wz-card", property: "backgroundColor", role: "surface-card" },
];

const speechSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-card`, selector: ".poph-sp__card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-preview-card`, selector: ".poph-sp__preview", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-preview-body`,
        selector: ".poph-sp__preview-body",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-input`, selector: ".poph-sp .sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-muted`, selector: ".poph-sp__preview-empty", property: "color", role: "text-muted-card" },
    { name: `${prefix}-save`, selector: ".poph-ag-save", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-accent`, selector: ".poph-sp__link", property: "color", role: "accent-ink" },
    { name: `${prefix}-secondary`, selector: ".poph-sp .sofa-field__label", property: "color", role: "text-secondary" },
];

const knowledgeTabSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-summary`, selector: ".poph-knw__summary", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-groups`, selector: ".poph-knw__groups", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-detail`, selector: ".poph-knw__detail", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-row`,
        selector: ".poph-knw__group:not(.poph-knw__group--selected)",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-row-selected`, selector: ".poph-knw__group--selected", property: "backgroundColor", role: "hover" },
    { name: `${prefix}-snippet`, selector: ".poph-knw__snippet", property: "backgroundColor", role: "surface-card-control" },
    {
        name: `${prefix}-tag`,
        selector: ".poph-knw__snippet .sofa-tag",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-muted`, selector: ".poph-knw__detail-description", property: "color", role: "text-muted-card" },
    { name: `${prefix}-muted-time`, selector: ".poph-knw__group-time", property: "color", role: "text-muted-card" },
    { name: `${prefix}-line`, selector: ".poph-knw__divider", property: "backgroundColor", role: "line" },
];

const serviceSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-channel`, selector: ".poph-svc__channel", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-tile`,
        selector: ".poph-svc__channel--muted .poph-svc__channel-icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    { name: `${prefix}-handoff`, selector: ".poph-svc__handoff", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-select`, selector: ".poph-svc .sofa-select", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-muted`, selector: ".poph-svc__handoff-note", property: "color", role: "text-muted-card" },
    { name: `${prefix}-save`, selector: ".poph-ag-save", property: "backgroundColor", role: "surface-card" },
];

const filesSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-card`, selector: ".poph-files__card", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-head`,
        selector: ".poph-files__table thead th",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-tag`,
        selector: ".poph-files__file .sofa-tag",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-action`,
        selector: ".poph-files__actions .sofa-icon-button",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-muted`, selector: ".poph-files__footer", property: "color", role: "text-muted-card" },
    { name: `${prefix}-primary`, selector: ".poph-files__name", property: "color", role: "text-primary" },
    { name: `${prefix}-danger`, selector: ".poph-files__icon-danger", property: "color", role: "danger" },
];

const testSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-list`, selector: ".poph-tst__list", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-chat`, selector: ".poph-tst__chat", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-row-active`,
        selector: ".poph-tst__conversation--active",
        property: "backgroundColor",
        role: "hover",
    },
    {
        name: `${prefix}-bubble-client`,
        selector: ".poph-tst__bubble--client",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-bubble-agent`,
        selector: ".poph-tst__bubble--agent",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    { name: `${prefix}-composer`, selector: ".poph-tst__field", property: "backgroundColor", role: "surface-card-control" },
    {
        name: `${prefix}-attach`,
        selector: ".poph-tst__attach",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-muted`, selector: ".poph-tst__conversation-time", property: "color", role: "text-muted-card" },
    { name: `${prefix}-stamp`, selector: ".poph-tst__stamp", property: "color", role: "text-muted-card" },
    { name: `${prefix}-line`, selector: ".poph-tst__chat-head", property: "borderBottomColor", role: "line" },
];

const testHover = (prefix) => [
    {
        name: `${prefix}-row-hover`,
        selector: ".poph-tst__conversation:not(.poph-tst__conversation--active)",
        property: "backgroundColor",
        role: "hover",
    },
];

const knowledgeTabHover = (prefix) => [
    {
        name: `${prefix}-row-hover`,
        selector: ".poph-knw__group:not(.poph-knw__group--selected)",
        property: "backgroundColor",
        role: "hover",
    },
];

const libraryHover = (prefix) => [
    {
        name: `${prefix}-row-hover`,
        selector: ".poph-klib-group:not(.poph-klib-group--selected)",
        property: "backgroundColor",
        role: "hover",
    },
];

const catalogHover = (prefix) => [
    {
        name: `${prefix}-filter-hover`,
        selector: ".poph-cat .sofa-filter-chip",
        property: "backgroundColor",
        role: "hover",
    },
];

const libraryEmptyHover = (prefix) => [
    {
        name: `${prefix}-suggestion-hover`,
        selector: ".poph-klib-empty__suggestion",
        property: "backgroundColor",
        role: "hover",
    },
];

const testEmptySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-list`, selector: ".poph-tst__list", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-empty`, selector: ".poph-tst__list-empty", property: "color", role: "text-muted-card" },
];

const advancedSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-card`, selector: ".poph-av__card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-gate`, selector: ".poph-av__gate", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-input`, selector: ".poph-av .sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-muted`, selector: ".poph-av__provider", property: "color", role: "text-muted-card" },
    { name: `${prefix}-save`, selector: ".poph-ag-save", property: "backgroundColor", role: "surface-card" },
];

const catalogSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-table`, selector: ".poph-cat-table", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-head`,
        selector: ".poph-cat-table .sofa-table__th",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    { name: `${prefix}-chip`, selector: ".poph-cat-chip", property: "backgroundColor", role: "surface-card-control" },
    {
        name: `${prefix}-search`,
        selector: ".poph-cat-toolbar__search .sofa-search-field__box",
        property: "backgroundColor",
        role: "surface-panel-field",
    },
    { name: `${prefix}-filter`, selector: ".poph-cat .sofa-filter-chip", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-muted`, selector: ".poph-cat-cell__muted", property: "color", role: "text-muted-card" },
    {
        name: `${prefix}-action`,
        selector: ".poph-cat-table .sofa-icon-button",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-primary`, selector: ".poph-cat-cell__title", property: "color", role: "text-primary" },
];

const catalogCategorySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-table`, selector: ".poph-cat-table", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-head`,
        selector: ".poph-cat-table .sofa-table__th",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    { name: `${prefix}-chip`, selector: ".poph-cat-chip", property: "backgroundColor", role: "surface-card-control" },
    {
        name: `${prefix}-search`,
        selector: ".poph-cat-toolbar__search .sofa-search-field__box",
        property: "backgroundColor",
        role: "surface-panel-field",
    },
    { name: `${prefix}-filter`, selector: ".poph-cat .sofa-filter-chip", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-muted`, selector: ".poph-cat-table__hint", property: "color", role: "text-muted-card" },
    {
        name: `${prefix}-action`,
        selector: ".poph-cat-table .sofa-icon-button",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    { name: `${prefix}-primary`, selector: ".poph-cat-cell__title", property: "color", role: "text-primary" },
];

const catalogEmptySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-state`, selector: ".poph-cat-state", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-muted`,
        selector: ".poph-cat-state .sofa-state__description",
        property: "color",
        role: "text-muted-card",
    },
];

const librarySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-groups`, selector: ".poph-klib-groups", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-detail`, selector: ".poph-klib-detail", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-row`,
        selector: ".poph-klib-group:not(.poph-klib-group--selected)",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-row-selected`,
        selector: ".poph-klib-group--selected",
        property: "backgroundColor",
        role: "hover",
    },
    { name: `${prefix}-chip`, selector: ".poph-klib-chip", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-item`, selector: ".poph-klib-item", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-muted`, selector: ".poph-klib-item__meta", property: "color", role: "text-muted-card" },
    {
        name: `${prefix}-filter`,
        selector: ".poph-klib .sofa-filter-chip",
        property: "backgroundColor",
        role: "surface-panel-chip",
    },
    {
        name: `${prefix}-search`,
        selector: ".poph-klib-toolbar__search .sofa-search-field__box",
        property: "backgroundColor",
        role: "surface-panel-field",
    },
    {
        name: `${prefix}-search-detail`,
        selector: ".poph-klib-detail__search .sofa-search-field__box",
        property: "backgroundColor",
        role: "surface-card-control",
    },
];

const libraryTableSpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-table`, selector: ".poph-klib-table", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-head`,
        selector: ".poph-klib-table .sofa-table__th",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    {
        name: `${prefix}-muted`,
        selector: ".poph-klib-table__description",
        property: "color",
        role: "text-muted-card",
    },
    { name: `${prefix}-hint`, selector: ".poph-klib-table__hint", property: "color", role: "text-muted-card" },
    {
        name: `${prefix}-action`,
        selector: ".poph-klib-table .sofa-icon-button",
        property: "backgroundColor",
        role: "surface-card-control",
    },
];

const libraryEmptySpecs = (prefix) => [
    ...shell(prefix),
    { name: `${prefix}-card`, selector: ".poph-klib-empty", property: "backgroundColor", role: "surface-card" },
    {
        name: `${prefix}-tile`,
        selector: ".poph-klib-empty__icon",
        property: "backgroundColor",
        role: "surface-card-tile",
    },
    { name: `${prefix}-muted`, selector: ".poph-klib-empty__body", property: "color", role: "text-muted-card" },
    {
        name: `${prefix}-suggestion`,
        selector: ".poph-klib-empty__suggestion",
        property: "backgroundColor",
        role: "surface-card-control",
    },
    {
        name: `${prefix}-muted-suggestion`,
        selector: ".poph-klib-empty__suggestion-body",
        property: "color",
        role: "text-muted-card",
    },
];

async function fillWizard(page) {
    await page.fill(".poph-wz-step--identity .sofa-input", "Bia Support");
    await page.selectOption(".poph-wz-step--identity .sofa-select", "dep_recepcao");
}

async function advanceWizard(page, step) {
    await page.locator(".poph-wz__next").click();
    if (step === 2) await page.waitForSelector(".poph-wz-tpl", { timeout: 10_000 });
    if (step === 3) await page.waitForSelector(".poph-wz-group", { timeout: 10_000 });
    if (step === 4) await page.waitForSelector(".poph-wz-review", { timeout: 10_000 });
}

const VIEWS = [
    {
        id: "agents-list",
        url: `/orgs/${ORG}/agents`,
        waitFor: ".poph-al-table",
        specs: listSpecs,
        hover: listHover,
    },
    {
        id: "agents-empty",
        url: `/orgs/${EMPTY_ORG}/agents`,
        waitFor: ".poph-al-empty",
        specs: listEmptySpecs,
    },
    {
        id: "agent-new-1",
        url: `/orgs/${ORG}/agents/new`,
        waitFor: ".poph-wz-card",
        specs: wizardOneSpecs,
    },
    {
        id: "agent-new-2",
        url: `/orgs/${ORG}/agents/new`,
        waitFor: ".poph-wz-card",
        prepare: async (page) => {
            await fillWizard(page);
            await advanceWizard(page, 2);
        },
        specs: wizardTwoSpecs,
    },
    {
        id: "agent-new-3",
        url: `/orgs/${ORG}/agents/new`,
        waitFor: ".poph-wz-card",
        prepare: async (page) => {
            await fillWizard(page);
            await advanceWizard(page, 2);
            await advanceWizard(page, 3);
        },
        specs: wizardThreeSpecs,
    },
    {
        id: "agent-new-4",
        url: `/orgs/${ORG}/agents/new`,
        waitFor: ".poph-wz-card",
        prepare: async (page) => {
            await fillWizard(page);
            await advanceWizard(page, 2);
            await advanceWizard(page, 3);
            await advanceWizard(page, 4);
        },
        specs: wizardFourSpecs,
    },
    {
        id: "agent-instructions",
        url: `/orgs/${ORG}/agents/ag_bia/instructions`,
        waitFor: ".poph-sp__card",
        specs: speechSpecs,
    },
    {
        id: "agent-knowledge",
        url: `/orgs/${ORG}/agents/ag_bia/knowledge-base`,
        waitFor: ".poph-knw__detail",
        specs: knowledgeTabSpecs,
        hover: knowledgeTabHover,
    },
    {
        id: "agent-service",
        url: `/orgs/${ORG}/agents/ag_bia/atendimento`,
        waitFor: ".poph-svc__handoff",
        specs: serviceSpecs,
    },
    {
        id: "agent-files",
        url: `/orgs/${ORG}/agents/ag_bia/files`,
        waitFor: ".poph-files__card",
        specs: filesSpecs,
    },
    {
        id: "agent-test",
        url: `/orgs/${ORG}/agents/ag_bia/test-chat`,
        waitFor: ".poph-tst__bubble--agent",
        specs: testSpecs,
        hover: testHover,
    },
    {
        id: "agent-test-empty",
        url: `/orgs/${ORG}/agents/ag_leo/test-chat`,
        waitFor: ".poph-tst__list-empty",
        specs: testEmptySpecs,
    },
    {
        id: "agent-advanced",
        url: `/orgs/${ORG}/agents/ag_bia/avancado`,
        waitFor: ".poph-av__gate",
        specs: advancedSpecs,
    },
    {
        id: "catalog-products",
        url: `/orgs/${ORG}/products`,
        waitFor: ".poph-cat-table",
        specs: catalogSpecs,
        hover: catalogHover,
    },
    {
        id: "catalog-categories",
        url: `/orgs/${ORG}/products/categories`,
        waitFor: ".poph-cat-table",
        specs: catalogCategorySpecs,
    },
    {
        id: "catalog-products-empty",
        url: `/orgs/${EMPTY_ORG}/products`,
        waitFor: ".poph-cat-state",
        specs: catalogEmptySpecs,
    },
    {
        id: "catalog-categories-empty",
        url: `/orgs/${EMPTY_ORG}/products/categories`,
        waitFor: ".poph-cat-state",
        specs: catalogEmptySpecs,
    },
    {
        id: "knowledge",
        url: `/orgs/${ORG}/knowledge`,
        waitFor: ".poph-klib-detail",
        specs: librarySpecs,
        hover: libraryHover,
    },
    {
        id: "knowledge-table",
        url: `/orgs/${ORG}/knowledge`,
        waitFor: ".poph-klib-detail",
        prepare: async (page) => {
            await page.locator(".poph-klib-view__btn", { hasText: "Table" }).click();
            await page.waitForSelector(".poph-klib-table .sofa-table__th", { timeout: 10_000 });
        },
        specs: libraryTableSpecs,
    },
    {
        id: "knowledge-empty",
        url: `/orgs/${EMPTY_ORG}/knowledge`,
        waitFor: ".poph-klib-empty",
        specs: libraryEmptySpecs,
        hover: libraryEmptyHover,
    },
];

async function openPage(browser, theme, viewport) {
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme, orgs, viewport }) => {
            localStorage.setItem("poph-console.theme", theme);
            localStorage.setItem("poph-console.rail", viewport.width > 900 ? "expanded" : "collapsed");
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
        { theme, orgs: ORGS, viewport },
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
        await Promise.all(
            Array.from(document.images).map((image) =>
                image.decode().catch(() => undefined),
            ),
        );
    });
    await page.waitForTimeout(120);
}

async function capture(browser, theme, viewport, view, outDir, tag) {
    const { context, page } = await openPage(browser, theme, viewport);
    await page.goto(`${BASE_URL}${view.url}`, { waitUntil: "networkidle" });
    if (viewport === NARROW) {
        await page.waitForSelector(".poph-app", { timeout: 20_000 });
        await page.waitForTimeout(500);
    } else {
        await page.waitForSelector(view.waitFor, { timeout: 20_000 });
        if (view.prepare) await view.prepare(page);
        await page.waitForTimeout(350);
    }
    await stabilize(page);
    const specs = viewport === NARROW ? shell(tag) : view.specs(tag);
    const values = await measure(page, specs);
    if (view.hover && viewport !== NARROW) {
        Object.assign(values, await measureHover(page, view.hover(tag)));
    }
    const suffix = viewport === NARROW ? "narrow" : "wide";
    const shot = await page.screenshot({
        path: path.join(outDir, `${theme}-${suffix}-${view.id}.png`),
    });
    await context.close();
    return {
        values,
        shot,
        specs: [...specs, ...(view.hover && viewport !== NARROW ? view.hover(tag) : [])],
    };
}

const args = process.argv.slice(2);
const getArg = (name, fallback) => {
    const index = args.indexOf(`--${name}`);
    return index === -1 ? fallback : (args[index + 1] ?? fallback);
};
const OUT = path.resolve(getArg("out", "claro-v2-proof-agents"));
const THEMES = getArg("themes", "light,dark").split(",");
const BASELINE = args.includes("--baseline");
const COMPARE = getArg("compare", "");
const BASE_URL = getArg("base-url", "http://127.0.0.1:5199");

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
            "--disable-partial-raster",
            "--run-all-compositor-stages-before-draw",
            "--disable-new-content-rendering-timeout",
        ],
    });
    const captureData = {};
    for (const theme of THEMES) {
        captureData[theme] = {};
        for (const view of VIEWS) {
            for (const viewport of [WIDE, NARROW]) {
                const tag = viewport === NARROW ? `${view.id}-narrow` : view.id;
                const result = await capture(browser, theme, viewport, view, OUT, tag);
                if (viewport === WIDE) captureData[theme][view.id] = result;
                else captureData[theme][`${view.id}-narrow`] = { ...result, narrow: true };
            }
        }
    }
    await browser.close();

    const summary = {
        generated_at: new Date().toISOString(),
        base_url: BASE_URL,
        themes: {},
        light: [],
        dark: [],
    };
    for (const theme of THEMES) {
        const styles = {};
        const screenshots = {};
        for (const [viewId, result] of Object.entries(captureData[theme])) {
            styles[viewId] = result.values;
            const pixels = pixelSha256(result.shot);
            screenshots[viewId] = {
                png: `${theme}-${result.narrow ? "narrow" : "wide"}-${viewId}.png`,
                file_sha256: createHash("sha256").update(result.shot).digest("hex"),
                pixel_sha256: pixels.sha256,
                width: pixels.width,
                height: pixels.height,
            };
            if (theme === "light" && !BASELINE && !result.narrow) {
                for (const spec of result.specs) {
                    if (!spec.role) continue;
                    const expected = LIGHT[spec.role];
                    const measured = result.values[spec.name] ?? null;
                    summary.light.push({
                        view: viewId,
                        name: spec.name,
                        role: spec.role,
                        expected,
                        measured,
                        ok: expected === measured,
                    });
                }
            }
        }
        await writeFile(path.join(OUT, `${theme}-styles.json`), `${JSON.stringify(styles, null, 2)}\n`);
        await writeFile(
            path.join(OUT, `${theme}-screenshots.json`),
            `${JSON.stringify(screenshots, null, 2)}\n`,
        );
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
        for (const view of Object.keys(candidate)) {
            if (!(view in baseline)) differences.push({ view, name: "<view>", base: null, candidate: "present" });
        }
        const baseMeta = JSON.parse(await readFile(path.join(COMPARE, "dark-screenshots.json"), "utf8"));
        const candidateMeta = JSON.parse(await readFile(path.join(OUT, "dark-screenshots.json"), "utf8"));
        const shots = [];
        for (const view of Object.keys(baseMeta)) {
            const basePixels = baseMeta[view].pixel_sha256 ?? baseMeta[view].sha256;
            const candidatePixels = candidateMeta[view]?.pixel_sha256 ?? candidateMeta[view]?.sha256 ?? null;
            shots.push({
                view,
                same: basePixels === candidatePixels,
                base: basePixels,
                candidate: candidatePixels,
            });
        }
        summary.dark_compare = { style_differences: differences, screenshots: shots };
        await writeFile(path.join(OUT, "dark-compare.json"), `${JSON.stringify(summary.dark_compare, null, 2)}\n`);
        console.log(`dark style differences: ${differences.length}`);
        for (const difference of differences) {
            console.log(
                `  ${difference.view} ${difference.name}: ${difference.base} -> ${difference.candidate}`,
            );
        }
        const changed = shots.filter((shot) => !shot.same);
        console.log(`dark screenshots identical: ${shots.length - changed.length}/${shots.length}`);
        for (const shot of changed) console.log(`  different: ${shot.view}`);
        if (differences.length > 0 || changed.length > 0) process.exitCode = 1;
    }

    if (THEMES.includes("light") && !BASELINE) {
        const failed = summary.light.filter((row) => !row.ok);
        console.log(`light checks: ${summary.light.length}, failures: ${failed.length}`);
        for (const row of failed) {
            console.log(
                `  ${row.view} ${row.name} (${row.role}): expected ${row.expected}, measured ${row.measured}`,
            );
        }
        if (failed.length > 0) process.exitCode = 1;
    }
    console.log(`evidence written to ${OUT}`);
}

await main();
