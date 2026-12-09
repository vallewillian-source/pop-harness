import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const ORG = "org_claro";
const NOW = Date.UTC(2026, 11, 9, 15, 0, 0);

const LIGHT = {
    bg: "rgb(206, 213, 220)",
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
    "accent-ink": "rgb(110, 72, 6)",
    "rail-hover": "rgb(209, 215, 221)",
    danger: "rgb(166, 29, 29)",
    "qr-white": "rgb(255, 255, 255)",
    none: "none",
};

const ORGANIZATION = {
    id: ORG,
    name: "Aurora Clinic",
    slug: "clinica-aurora",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};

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
        created_at: NOW - 172_800_000,
        updated_at: NOW - 172_800_000,
    },
];

const DEPARTMENTS = [
    {
        id: "dep_recepcao",
        org_id: ORG,
        name: "Reception",
        description: "First contact and scheduling",
        status: "active",
        version: 3,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 3_600_000,
    },
    {
        id: "dep_comercial",
        org_id: ORG,
        name: "Sales",
        description: "Quotes and follow-up",
        status: "active",
        version: 1,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 7_200_000,
    },
    {
        id: "dep_financeiro",
        org_id: ORG,
        name: "Finance",
        description: "",
        status: "inactive",
        version: 2,
        created_at: NOW - 86_400_000,
        updated_at: NOW - 86_400_000,
    },
];

const TOKENS = [
    {
        id: "tok_1",
        org_id: ORG,
        label: "Integração site",
        status: "active",
        created_at: NOW - 86_400_000,
        revoked_at: null,
    },
    {
        id: "tok_2",
        org_id: ORG,
        label: "Automação antiga",
        status: "revoked",
        created_at: NOW - 172_800_000,
        revoked_at: NOW - 3_600_000,
    },
];

const INTEGRATIONS = {
    ag_bia: [
        {
            id: "int_bia",
            kind: "whatsapp",
            status: "active",
            connection_state: "disconnected",
            version: 4,
            has_secret: true,
            configuration: { phone: "+55 11 99999-0000", instance: "aurora" },
        },
        {
            id: "int_bia2",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 2,
            has_secret: true,
            configuration: { phone: "+55 11 98888-0000", instance: "aurora-2" },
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
            configuration: { public_url: "https://aurora.example/chat" },
        },
    ],
};

const MATRIX_STATE = {
    backlog: { messages: 0, oldest_seconds: 0 },
    connected: true,
    enabled: true,
    enabled_at: NOW - 86_400_000,
    last_failure: null,
    org_id: ORG,
    pending_failures: 0,
    updated_at: NOW - 3_600_000,
};

const MATRIX_SPACES = [
    {
        alias: "#dep_recepcao:aurora.example",
        created_at: NOW - 86_400_000,
        department_id: "dep_recepcao",
        department_name: "Reception",
        origin: "auto",
        space_room_id: "!recepcao:aurora.example",
        updated_at: NOW - 3_600_000,
    },
    {
        alias: "#dep_comercial:aurora.example",
        created_at: NOW - 86_400_000,
        department_id: "dep_comercial",
        department_name: "Sales",
        origin: "linked",
        space_room_id: "!comercial:aurora.example",
        updated_at: NOW - 7_200_000,
    },
];

const PLUGINS = [
    { kind: "whatsapp", situation: "ok", name: "EvolutionAPI", version: "2.1.0" },
    { kind: "matrix", situation: "ok", name: "Synapse", version: "1.98" },
];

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

const QR_PATTERN =
    "data:image/svg+xml;base64," +
    Buffer.from(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges">' +
            '<rect width="21" height="21" fill="#fff"/>' +
            '<path fill="#000" d="M1 1h7v7H1zM13 1h7v7h-7zM1 13h7v7H1zM3 3h3v3H3zM15 3h3v3h-3zM3 15h3v3H3zM9 1h1v2H9zM10 3h1v1h-1zM9 5h1v3H9zM11 2h1v2h-1zM9 9h3v1H9zM13 9h1v2h-1zM15 9h1v1h-1zM18 9h2v1h-2zM11 11h2v1h-2zM14 11h2v1h-2zM17 11h3v1h-3zM10 13h1v2h-1zM12 13h2v2h-2zM16 13h1v2h-1zM18 13h2v2h-2zM9 16h2v1H9zM12 16h1v2h-1zM14 16h3v2h-3zM19 16h1v2h-1zM10 19h2v1h-2zM14 19h1v1h-1zM17 19h2v1h-2z"/>' +
            "</svg>",
    ).toString("base64");

const ACCOUNT_CONFIG = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "external",
    pop_auth: true,
};

const TOKEN_CONFIG = { ...ACCOUNT_CONFIG, auth_mode: "token", pop_auth: false };

function json(body, status = 200) {
    return { status, contentType: "application/json", body: JSON.stringify(body) };
}

let uiConfig = ACCOUNT_CONFIG;

async function routeRequest(route) {
    const url = new URL(route.request().url());
    const requestPath = url.pathname;
    const method = route.request().method();
    if (requestPath === "/admin/v1/ui-config") return route.fulfill(json(uiConfig));
    if (requestPath === "/healthz") return route.fulfill(json(HEALTH));
    if (requestPath === "/metrics") return route.fulfill({ status: 200, contentType: "text/plain", body: METRICS });
    if (requestPath === "/admin/v1/orgs") {
        return route.fulfill(json({ items: [{ ...ORGANIZATION, agents_active_count: 2 }] }));
    }
    const match = requestPath.match(/^\/admin\/v1\/orgs\/([^/]+)(\/.*)?$/);
    if (match) {
        const rest = match[2] ?? "";
        if (rest === "" && method === "GET") return route.fulfill(json(ORGANIZATION));
        if (rest === "/agents") return route.fulfill(json({ items: AGENTS }));
        if (rest === "/departments") return route.fulfill(json({ items: DEPARTMENTS }));
        if (rest === "/department-invites") return route.fulfill(json({ invites: [] }));
        if (rest === "/tokens") return route.fulfill(json({ items: TOKENS }));
        if (rest === "/manifests") return route.fulfill(json({ items: PLUGINS }));
        if (rest === "/matrix" && method === "GET") return route.fulfill(json(MATRIX_STATE));
        if (rest === "/matrix/spaces") return route.fulfill(json({ items: MATRIX_SPACES }));
        if (rest === "/events") return route.fulfill({ status: 204, body: "" });
        if (rest === "/operation") {
            return route.fulfill(
                json({
                    queue: { count: 2, oldest_waiting_at: NOW - 600_000, department_id: null, department_name: null },
                    ai: { count: 7, by_agent: [] },
                    team: { count: 2, mine: 0 },
                    channels: { connected: 2, total: 3, online: true, items: [] },
                    generated_at: NOW,
                }),
            );
        }
        const agentMatch = rest.match(/^\/agents\/([^/]+)\/(.+)$/);
        if (agentMatch) {
            const agent = decodeURIComponent(agentMatch[1]);
            const tail = agentMatch[2];
            if (tail === "integrations") {
                return route.fulfill(
                    json({ items: INTEGRATIONS[agent] ?? [], next_cursor: null }),
                );
            }
            if (tail === "integrations/int_bia/whatsapp/qrcode") {
                return route.fulfill(
                    json({
                        qrcode: { base64: QR_PATTERN, code: "proof", count: 1 },
                        pairing_code: "ABCD-1234",
                        state: "connecting",
                        connection_state: "connecting",
                        instance: "aurora",
                        expires_at: NOW + 60_000,
                    }),
                );
            }
            if (tail === "integrations/int_bia/whatsapp/state") {
                return route.fulfill(
                    json({ state: "connecting", connection_state: "connecting", instance: "aurora" }),
                );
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
        if (spec.hover !== undefined) {
            await page.hover(spec.hover);
            await page.waitForTimeout(40);
        }
        const value = await page.evaluate(
            ({ selector, property, pseudo }) => {
                const element = document.querySelector(selector);
                if (element === null) return null;
                return getComputedStyle(element, pseudo ?? null)[property] ?? null;
            },
            { selector: spec.selector, property: spec.property, pseudo: spec.pseudo },
        );
        values[spec.name] = value === null ? null : normalizeColor(value);
        if (spec.hover !== undefined) await page.mouse.move(1, 1);
    }
    return values;
}

const common = (prefix) => [
    { name: `${prefix}-bg`, selector: ".poph-app", property: "backgroundColor", role: "bg" },
    { name: `${prefix}-rail`, selector: ".poph-navrail", property: "backgroundColor", role: "surface-panel" },
];

const companiesSurface = (prefix) => [
    ...common(prefix).filter((item) => !item.name.endsWith("-rail")),
    { name: `${prefix}-topbar`, selector: ".poph-topbar-app", property: "backgroundColor", role: "surface-panel" },
    { name: `${prefix}-line`, selector: ".poph-cos-head", property: "borderBottomColor", role: "line" },
    { name: `${prefix}-card-table`, selector: ".poph-cos-table-wrap", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-header-table`, selector: ".poph-cos-table th", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-header-text`, selector: ".poph-cos-table th", property: "color", role: "text-muted-card" },
    { name: `${prefix}-search`, selector: ".poph-cos-toolbar__search .sofa-search-field__box", property: "backgroundColor", role: "surface-panel-field" },
    { name: `${prefix}-filter`, selector: ".poph-cos-toolbar .sofa-filter-chip", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-count`, selector: ".poph-cos-head__count", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-icon`, selector: ".poph-cos-icon", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-mono`, selector: ".poph-cos-mono", property: "color", role: "text-muted-card" },
    { name: `${prefix}-title`, selector: ".poph-cos-head__title", property: "color", role: "text-primary" },
    { name: `${prefix}-description`, selector: ".poph-cos-head__description", property: "color", role: "text-muted" },
    { name: `${prefix}-hover-row`, selector: ".poph-cos-table tbody tr", property: "backgroundColor", role: "hover", hover: ".poph-cos-table tbody tr" },
];

const companyDataSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-line`, selector: ".poph-page-header__tabs", property: "borderBottomColor", role: "line" },
    { name: `${prefix}-panel`, selector: ".poph-co-panel", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-title`, selector: ".poph-co-panel__title", property: "color", role: "text-primary" },
    { name: `${prefix}-muted`, selector: ".poph-co-ids dt", property: "color", role: "text-muted-card" },
    { name: `${prefix}-input`, selector: ".poph-co-panel .sofa-input.sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-savebar`, selector: ".poph-co-savebar", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-savebar-state`, selector: ".poph-co-savebar__state", property: "color", role: "text-muted-card" },
];

const companyAiSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-panel`, selector: ".poph-co-panel", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-use`, selector: ".poph-co-ai__use", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-provider`, selector: ".poph-co-ai__provider", property: "color", role: "text-muted-card" },
    { name: `${prefix}-tag`, selector: ".poph-co-ai__agent .sofa-tag", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-name`, selector: ".poph-co-ai__agent-name", property: "color", role: "text-primary" },
];

const companyAccessSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-panel`, selector: ".poph-co-panel", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-table`, selector: ".poph-co-table-wrap", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-header`, selector: ".poph-co-table th", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-header-text`, selector: ".poph-co-table th", property: "color", role: "text-muted-card" },
    { name: `${prefix}-scope`, selector: ".poph-co-scope", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-count`, selector: ".poph-co-access__count", property: "color", role: "text-muted-card" },
    { name: `${prefix}-label`, selector: ".poph-co-table__label", property: "color", role: "text-primary" },
    { name: `${prefix}-muted`, selector: ".poph-co-table .poph-co-muted", property: "color", role: "text-muted-card" },
];

const companyBackupSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-panel`, selector: ".poph-co-panel", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-file`, selector: ".poph-co-backup__file", property: "backgroundColor", role: "surface-panel-field" },
    { name: `${prefix}-muted`, selector: ".poph-co-panel .poph-co-muted", property: "color", role: "text-muted-card" },
];

const teamSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-table`, selector: ".poph-team-table.sofa-table", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-header`, selector: ".poph-team-table .sofa-table__th", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-header-text`, selector: ".poph-team-table .sofa-table__th", property: "color", role: "text-muted-card" },
    { name: `${prefix}-icon`, selector: ".poph-team-icon", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-chip`, selector: ".poph-team-chip:not(.poph-team-chip--more)", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-mono`, selector: ".poph-team-mono", property: "color", role: "text-muted-card" },
    { name: `${prefix}-search`, selector: ".poph-team-toolbar__search .sofa-search-field__box", property: "backgroundColor", role: "surface-panel-field" },
    { name: `${prefix}-filter`, selector: ".poph-team-toolbar .sofa-filter-chip", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-title`, selector: ".poph-team-cell__title", property: "color", role: "text-primary" },
    { name: `${prefix}-hover-row`, selector: ".poph-team-table .sofa-table__row", property: "backgroundColor", role: "hover", hover: ".poph-team-table .sofa-table__row" },
];

const channelsSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-card`, selector: ".poph-ch-card.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-tile`, selector: ".poph-ch-card__icon:not(.poph-ch-card__icon--whatsapp):not(.poph-ch-card__icon--site):not(.poph-ch-card__icon--danger)", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-detail`, selector: ".poph-ch-detail:not(.poph-ch-detail--danger)", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-detail-label`, selector: ".poph-ch-detail__label", property: "color", role: "text-muted-card" },
    { name: `${prefix}-agent`, selector: ".poph-ch-agent", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-connection`, selector: ".poph-ch-card__connection", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-panel`, selector: ".poph-ch-card__panel--element", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-how`, selector: ".poph-ch-how__card.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-how-title`, selector: ".poph-ch-how__card-title", property: "color", role: "text-primary" },
];

const whatsappConnectSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-stepper`, selector: ".poph-ch-wiz__stepper.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-card`, selector: ".poph-ch-wiz__card.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-step-number`, selector: ".poph-ch-wiz__step-number:not(.poph-ch-wiz__step-number--active):not(.poph-ch-wiz__step-number--done)", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-step-label`, selector: ".poph-ch-wiz__step-label:not(.poph-ch-wiz__step-label--active)", property: "color", role: "text-muted-card" },
    { name: `${prefix}-agent`, selector: ".poph-ch-wiz__agent:not(.poph-ch-wiz__agent--selected)", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-agent-selected`, selector: ".poph-ch-wiz__agent--selected", property: "backgroundColor" },
    { name: `${prefix}-agent-name`, selector: ".poph-ch-wiz__agent-name", property: "color", role: "text-primary" },
    { name: `${prefix}-agent-meta`, selector: ".poph-ch-wiz__agent-meta", property: "color", role: "text-secondary" },
    { name: `${prefix}-summary`, selector: ".poph-ch-wiz__summary.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-summary-eyebrow`, selector: ".poph-ch-wiz__eyebrow", property: "color", role: "text-muted-card" },
    { name: `${prefix}-summary-row`, selector: ".poph-ch-wiz__summary-row span", property: "color", role: "text-muted-card" },
];

const whatsappQrSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-card`, selector: ".poph-ch-wiz__card.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-qr-box`, selector: ".poph-ch-wiz__qr-box", property: "backgroundColor", role: "qr-white" },
    { name: `${prefix}-pairing`, selector: ".poph-ch-wiz__pairing", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-instruction`, selector: ".poph-ch-wiz__instructions p:not(.poph-ch-wiz__instructions-title)", property: "color", role: "text-secondary" },
];

const elementSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-line`, selector: ".poph-ch-el__header", property: "borderBottomColor", role: "line" },
    { name: `${prefix}-indicator`, selector: ".poph-ch-el__indicator.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-indicator-label`, selector: ".poph-ch-el__indicator-label", property: "color", role: "text-muted-card" },
    { name: `${prefix}-indicator-detail`, selector: ".poph-ch-el__indicator-detail", property: "color", role: "text-muted-card" },
    { name: `${prefix}-table`, selector: ".poph-ch-el__table.sofa-table", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-header`, selector: ".poph-ch-el__table th", property: "backgroundColor", role: "surface-card-tile" },
    { name: `${prefix}-header-text`, selector: ".poph-ch-el__table th", property: "color", role: "text-muted-card" },
    { name: `${prefix}-room`, selector: ".poph-ch-el__room", property: "color", role: "text-muted-card" },
];

const helpSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-shortcut`, selector: ".poph-interim__shortcut.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-term`, selector: ".poph-interim__grid .sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-tile`, selector: ".poph-interim__shortcut-icon", property: "color", role: "text-muted-card" },
    { name: `${prefix}-body`, selector: ".poph-interim__shortcut-body", property: "color", role: "text-muted-card" },
    { name: `${prefix}-key`, selector: ".poph-interim__key", property: "backgroundColor", role: "surface-panel-chip" },
    { name: `${prefix}-title`, selector: ".poph-interim__section-title", property: "color", role: "text-primary" },
    { name: `${prefix}-support-button`, selector: ".poph-interim__button", property: "backgroundColor", role: "surface-card-control" },
];

const diagnosticsSurface = (prefix) => [
    ...common(prefix),
    { name: `${prefix}-line`, selector: ".poph-dg-head", property: "borderBottomColor", role: "line" },
    { name: `${prefix}-panel`, selector: ".poph-dg-panel", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-check`, selector: ".poph-dg-check.sofa-card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-check-label`, selector: ".poph-dg-check__label", property: "color", role: "text-muted-card" },
    { name: `${prefix}-check-detail`, selector: ".poph-dg-check__detail", property: "color", role: "text-muted-card" },
    { name: `${prefix}-muted`, selector: ".poph-dg-panel .poph-dg-muted", property: "color", role: "text-muted-card" },
    { name: `${prefix}-metric-label`, selector: ".poph-dg-metrics .sofa-metric__label", property: "color", role: "text-muted-card" },
    { name: `${prefix}-value`, selector: ".poph-dg-check__value", property: "color", role: "text-primary" },
];

const authSurface = (prefix, mobile) => [
    { name: `${prefix}-bg`, selector: ".poph-auth", property: "backgroundColor", role: "bg" },
    ...(mobile
        ? []
        : [
              { name: `${prefix}-brand`, selector: ".poph-auth--account .poph-auth__brand", property: "backgroundColor", role: "bg" },
              { name: `${prefix}-brand-image`, selector: ".poph-auth--account .poph-auth__brand", property: "backgroundImage", role: "none" },
              { name: `${prefix}-brand-pseudo`, selector: ".poph-auth--account", property: "backgroundImage", pseudo: "::before", role: "none" },
              { name: `${prefix}-card`, selector: ".poph-auth--account .poph-auth__card", property: "backgroundColor", role: "surface-card" },
          ]),
    { name: `${prefix}-input`, selector: ".poph-auth__card .sofa-input.sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-title`, selector: ".poph-auth__title", property: "color", role: "text-primary" },
    { name: `${prefix}-subtitle`, selector: ".poph-auth__subtitle", property: "color", role: "text-muted-card" },
    { name: `${prefix}-switch`, selector: ".poph-auth__switch", property: "color", role: "text-muted-card" },
    { name: `${prefix}-legal-link`, selector: ".poph-auth__legal a", property: "color", role: "accent-ink" },
];

const authTokenSurface = (prefix) => [
    { name: `${prefix}-bg`, selector: ".poph-auth", property: "backgroundColor", role: "bg" },
    { name: `${prefix}-card`, selector: ".poph-auth--harness .poph-auth__card", property: "backgroundColor", role: "surface-card" },
    { name: `${prefix}-input`, selector: ".poph-auth__card .sofa-input.sofa-input", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-title`, selector: ".poph-auth__title", property: "color", role: "text-primary" },
    { name: `${prefix}-subtitle`, selector: ".poph-auth__subtitle", property: "color", role: "text-muted-card" },
];

const authSignupSurface = (prefix, mobile) => [
    ...authSurface(prefix, mobile).filter(
        (item) => !item.name.endsWith("-subtitle") && !item.name.endsWith("-switch"),
    ),
    { name: `${prefix}-subtitle`, selector: ".poph-auth__subtitle", property: "color", role: "text-secondary" },
    { name: `${prefix}-switch`, selector: ".poph-auth__switch", property: "color", role: "text-secondary" },
    { name: `${prefix}-plan`, selector: ".poph-auth__plan", property: "backgroundColor", role: "surface-card-control" },
    { name: `${prefix}-group`, selector: ".poph-auth__group-title", property: "color", role: "text-muted-card" },
];

const authResetSurface = (prefix, mobile) => [
    ...authSurface(prefix, mobile),
];

const VIEWS = [
    { id: "companies", path: "/empresas", wait: ".poph-cos-table", specs: companiesSurface("companies") },
    { id: "company-data", path: `/orgs/${ORG}/empresa/dados`, wait: ".poph-co-panel", specs: companyDataSurface("company-data"), mode: "advanced" },
    { id: "company-ai", path: `/orgs/${ORG}/empresa/ia`, wait: ".poph-co-ai__use", specs: companyAiSurface("company-ai") },
    { id: "company-access", path: `/orgs/${ORG}/empresa/acesso`, wait: ".poph-co-table", specs: companyAccessSurface("company-access") },
    { id: "company-backup", path: `/orgs/${ORG}/empresa/backup`, wait: ".poph-co-panel", specs: companyBackupSurface("company-backup") },
    { id: "team", path: `/orgs/${ORG}/equipe`, wait: ".poph-team-table .sofa-table__row", specs: teamSurface("team"), mode: "advanced" },
    { id: "channels", path: `/orgs/${ORG}/channels`, wait: ".poph-ch-card", specs: channelsSurface("channels") },
    { id: "whatsapp-connect", path: `/orgs/${ORG}/channels/whatsapp/connect`, wait: ".poph-ch-wiz__agent", specs: whatsappConnectSurface("whatsapp-connect") },
    {
        id: "whatsapp-qr",
        path: `/orgs/${ORG}/channels/whatsapp/connect?passo=2&agente=ag_bia`,
        wait: ".poph-ch-wiz__qr-box",
        specs: whatsappQrSurface("whatsapp-qr"),
        waitUntil: "domcontentloaded",
    },
    { id: "element", path: `/orgs/${ORG}/channels/element`, wait: ".poph-ch-el__table", specs: elementSurface("element") },
    { id: "help", path: `/orgs/${ORG}/ajuda`, wait: ".poph-interim__shortcut", specs: helpSurface("help"), mode: "advanced" },
    { id: "diagnostics", path: `/orgs/${ORG}/diagnostico`, wait: ".poph-dg-check", specs: diagnosticsSurface("diagnostics"), mode: "advanced" },
];

const AUTH_VIEWS = [
    { id: "auth-login", path: "/login", wait: ".poph-auth__title", specs: authSurface("auth-login", false), account: true },
    { id: "auth-login-mobile", path: "/login", wait: ".poph-auth__title", specs: authSurface("auth-login-mobile", true), account: true, mobile: true },
    { id: "auth-signup", path: "/signup", wait: ".poph-auth__plan", specs: authSignupSurface("auth-signup", false), account: true },
    { id: "auth-signup-mobile", path: "/signup", wait: ".poph-auth__plan", specs: authSignupSurface("auth-signup-mobile", true), account: true, mobile: true },
    { id: "auth-forgot", path: "/password/forgot", wait: ".poph-auth__title", specs: authSurface("auth-forgot", false), account: true },
    { id: "auth-reset", path: "/password/reset?token=proof-token", wait: ".poph-auth__title", specs: authResetSurface("auth-reset", false), account: true },
    { id: "auth-reset-mobile", path: "/password/reset?token=proof-token", wait: ".poph-auth__title", specs: authResetSurface("auth-reset-mobile", true), account: true, mobile: true },
    { id: "auth-token", path: "/login/token", wait: ".poph-auth__title", specs: authTokenSurface("auth-token"), account: false },
];

async function openSessionPage(browser, theme, viewport, mode = "essential") {
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme, org, mode }) => {
            localStorage.setItem("poph-console.theme", theme);
            localStorage.setItem("poph-console.rail", "expanded");
            localStorage.setItem("poph-console.mode", mode);
            localStorage.setItem("poph-console.locale", "en-US");
            sessionStorage.setItem(
                "poph-console.sessao",
                JSON.stringify({
                    token: "pophg_proof",
                    scope: "global",
                    orgs: [org],
                    kind: "token",
                    role: null,
                    level: "admin",
                    user: null,
                }),
            );
        },
        { theme, org: ORGANIZATION, mode },
    );
    const page = await context.newPage();
    await page.clock.setFixedTime(new Date(NOW));
    await page.route("**/*", routeRequest);
    return { context, page };
}

async function openAuthPage(browser, theme, viewport, account) {
    uiConfig = account ? ACCOUNT_CONFIG : TOKEN_CONFIG;
    const context = await browser.newContext({
        viewport,
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
    });
    await context.addInitScript(
        ({ theme }) => {
            localStorage.setItem("poph-console.theme", theme);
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
            "*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important}" +
            "*{scrollbar-width:none!important}*::-webkit-scrollbar{display:none!important}",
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
    await page.mouse.move(0, 0);
    await page.waitForTimeout(300);
}

async function capture(browser, theme, view) {
    const viewport = view.mobile ? { width: 390, height: 844 } : { width: 1920, height: 1080 };
    const open = view.account === undefined ? openSessionPage : openAuthPage;
    const { context, page } =
        view.account === undefined
            ? await open(browser, theme, viewport, view.mode ?? "essential")
            : await open(browser, theme, viewport, view.account);
    await page.goto(`${BASE_URL}${view.path}`, {
        waitUntil: view.waitUntil ?? "networkidle",
        timeout: 30_000,
    });
    await page.waitForSelector(view.wait, { timeout: 20_000 });
    await page.waitForTimeout(250);
    await stabilize(page);
    const values = await measure(page, view.specs);
    await page.mouse.move(0, 0);
    await page.waitForTimeout(120);
    const shot = await page.screenshot({
        path: path.join(OUT, `${theme}-${view.id}.png`),
        animations: "disabled",
    });
    await context.close();
    return { values, shot };
}

const args = process.argv.slice(2);
const getArg = (name, fallback) => {
    const index = args.indexOf(`--${name}`);
    return index === -1 ? fallback : (args[index + 1] ?? fallback);
};
const OUT = path.resolve(getArg("out", "claro-v2-proof-admin"));
const THEMES = getArg("themes", "light,dark").split(",");
const BASELINE = args.includes("--baseline");
const COMPARE = getArg("compare", "");
const BASE_URL = getArg("base-url", "http://127.0.0.1:5299");
const ALL = [...VIEWS, ...AUTH_VIEWS];

async function main() {
    await mkdir(OUT, { recursive: true });
    const browser = await chromium.launch({
        executablePath: CHROME,
        headless: true,
        args: ["--force-device-scale-factor=1", "--disable-lcd-text", "--disable-gpu"],
    });
    const captureResults = {};
    for (const theme of THEMES) {
        captureResults[theme] = {};
        for (const view of ALL) {
            captureResults[theme][view.id] = await capture(browser, theme, view);
        }
    }
    await browser.close();

    const summary = { generated_at: new Date().toISOString(), base_url: BASE_URL, themes: {}, light: [], dark: [] };
    for (const theme of THEMES) {
        const styles = {};
        for (const [viewId, result] of Object.entries(captureResults[theme])) {
            styles[viewId] = result.values;
            if (theme === "light" && !BASELINE) {
                const view = ALL.find((item) => item.id === viewId);
                for (const [name, value] of Object.entries(result.values)) {
                    const spec = view.specs.find((item) => item.name === name);
                    if (spec === undefined) continue;
                    if (spec.role === undefined) continue;
                    const expected = LIGHT[spec.role];
                    summary.light.push({
                        view: viewId,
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
                    view: viewId,
                    sha256: createHash("sha256").update(result.shot).digest("hex"),
                    styles: result.values,
                });
            }
        }
        await writeFile(path.join(OUT, `${theme}-styles.json`), `${JSON.stringify(styles, null, 2)}\n`);
        const metadata = {};
        for (const [viewId, result] of Object.entries(captureResults[theme])) {
            metadata[viewId] = {
                png: `${theme}-${viewId}.png`,
                sha256: createHash("sha256").update(result.shot).digest("hex"),
            };
        }
        await writeFile(path.join(OUT, `${theme}-screenshots.json`), `${JSON.stringify(metadata, null, 2)}\n`);
        summary.themes[theme] =
            theme === "light" && !BASELINE ? summary.light.every((row) => row.ok) : true;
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
