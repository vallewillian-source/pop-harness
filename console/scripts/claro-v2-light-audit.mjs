import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium } from "playwright-core";
import {
    CHROME,
    EMPTY_ORG,
    ORG,
    VARIANTS,
    openAnonymousPage,
    openSessionPage,
    routeRequest,
    setIntegrations,
    stabilize,
} from "./claro-v2-fixtures.mjs";

const THRESHOLD = { hex: "#ced5dc", luminance: 0.6588, lstar: 84.9 };

const PALETTE = {
    panel: "#ced5dc",
    card: "#c2cad2",
    tile: "#ced5dc",
    control: "#ced5dc",
    hover: "#bbc3cc",
    line: "#a9b3be",
};

const ALLOWLIST = [
    {
        selector: ".poph-whatsapp__qr-image",
        reason: "QR quiet zone: the scanner needs a pure white margin around the code.",
    },
    {
        selector: ".poph-ch-wiz__qr-box",
        reason: "QR quiet zone: the scanner needs a pure white margin around the code.",
    },
    {
        selector: "img",
        reason: "Raster image or logo artwork, not a surface.",
    },
    {
        selector: "svg",
        reason: "Icon or logo artwork, not a surface.",
    },
    {
        selector: "canvas",
        reason: "Chart canvas painted by the chart library.",
    },
    {
        selector: "video",
        reason: "Media element.",
    },
    {
        colors: ["#d2e8da"],
        reason: "Status success surface (pop/success-soft): a feedback tint that carries meaning; the light role contract defines no success surface value.",
    },
    {
        colors: ["#f3e4c4"],
        reason: "Status warning surface (poph/hero-warning-bg): the waiting-state tint that carries meaning; the light role contract defines no warning surface value.",
    },
    {
        colors: ["#d9e3f7"],
        reason: "Status information surface (pop/info-soft): the informational banner tint; the light role contract defines no information surface value.",
    },
    {
        colors: ["#f2d9a6"],
        reason: "Status attention surface (poph/hero-warning-seal, poph/hero-warning-chip, poph/step-seal-pending, pop/accent-soft): the queued and attention tint; it carries the waiting state and is not a neutral control fill.",
    },
    {
        colors: ["#bfe0cc"],
        reason: "Status success surface (poph/hero-success-seal, poph/hero-success-chip, poph/step-seal-success): the live and done tint; it carries the success state and is not a neutral control fill.",
    },
    {
        colors: ["#c6e4d2"],
        reason: "Status success action (poph/hero-success-button): the secondary action button inside the success hero; the fill carries the success state.",
    },
    {
        colors: ["#eedcbb"],
        reason: "Status warning surface (pop/warn-soft): the warning banner and queue owner tint; it carries meaning and the light role contract defines no warning surface value.",
    },
];

const ROLE_RULES = [
    [/icon-button|button--subtle|button-mini|btn/, "control"],
    [/avatar/, "control"],
    [/chip|badge|tag|pill|label/, "control"],
    [/input|field|select|textarea|search|composer/, "control"],
    [/__icon|icon-support/, "tile"],
    [/tile/, "tile"],
    [/drawer|modal|menu|popover|toast|tooltip/, "card"],
    [/card|panel|bubble|table|hero|banner|row|list/, "card"],
];

function roleFor(class_list) {
    const value = class_list.toLowerCase();
    for (const [pattern, role] of ROLE_RULES) {
        if (pattern.test(value)) return role;
    }
    return "panel";
}

function parseArgs() {
    const args = process.argv.slice(2);
    const get = (name, fallback) => {
        const index = args.indexOf(`--${name}`);
        return index === -1 ? fallback : (args[index + 1] ?? fallback);
    };
    return {
        out: path.resolve(get("out", "claro-v2-light-audit")),
        baseUrl: get("base-url", "http://127.0.0.1:5199"),
        tag: get("tag", ""),
        only: get("only", ""),
        scroll: !args.includes("--no-scroll"),
    };
}

const ARGS = parseArgs();

function gitValue(args) {
    const result = spawnSync("git", args, { cwd: path.resolve(import.meta.dirname, "../.."), encoding: "utf8" });
    return result.status === 0 ? result.stdout.trim() : null;
}

function linear(channel) {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
}

function luminance(color) {
    return 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
}

function isTooLight(color) {
    return luminance(color) > THRESHOLD.luminance + 0.0005;
}

function auditPage() {
    const THRESHOLD_LUMINANCE = 0.6588;
    const results = [];
    const effects = new Map();
    let elements = 0;
    let painted = 0;

    const toColor = (value) => {
        if (!value) return null;
        const text = value.trim();
        const rgb = text.match(/^rgba?\(([^)]+)\)$/);
        if (rgb) {
            const parts = rgb[1].split(/[ ,/]+/).filter(Boolean).map(Number);
            if (parts.length < 3) return null;
            return {
                r: parts[0],
                g: parts[1],
                b: parts[2],
                a: parts.length > 3 ? parts[3] : 1,
            };
        }
        const srgb = text.match(/^color\(srgb\s+([^)]+)\)$/);
        if (srgb) {
            const parts = srgb[1].split(/[ ,/]+/).filter(Boolean).map(Number);
            if (parts.length < 3) return null;
            return {
                r: parts[0] * 255,
                g: parts[1] * 255,
                b: parts[2] * 255,
                a: parts.length > 3 ? parts[3] : 1,
            };
        }
        return null;
    };

    const over = (foreground, background) => {
        const alpha = foreground.a ?? 1;
        return {
            r: foreground.r * alpha + background.r * (1 - alpha),
            g: foreground.g * alpha + background.g * (1 - alpha),
            b: foreground.b * alpha + background.b * (1 - alpha),
            a: 1,
        };
    };

    const linear = (channel) => {
        const value = channel / 255;
        return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
    };

    const luminance = (color) =>
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);

    const toHex = (color) => {
        const channel = (value) =>
            Math.max(0, Math.min(255, Math.round(value)))
                .toString(16)
                .padStart(2, "0");
        return `#${channel(color.r)}${channel(color.g)}${channel(color.b)}`;
    };

    const pathOf = (element) => {
        const parts = [];
        let node = element;
        let depth = 0;
        while (node && node.nodeType === 1 && depth < 4 && node !== document.documentElement) {
            const classNames = (node.getAttribute("class") ?? "")
                .trim()
                .split(/\s+/)
                .filter(Boolean)
                .slice(0, 3);
            let part = node.tagName.toLowerCase();
            if (classNames.length > 0) part += `.${classNames.join(".")}`;
            parts.unshift(part);
            node = node.parentElement;
            depth += 1;
        }
        return parts.join(" > ");
    };

    const skipTags = new Set([
        "IMG",
        "SVG",
        "PATH",
        "CANVAS",
        "VIDEO",
        "PICTURE",
        "SOURCE",
        "SCRIPT",
        "STYLE",
        "LINK",
        "META",
        "NOSCRIPT",
        "TEMPLATE",
        "HEAD",
    ]);

    const root = document.body;
    for (const element of document.querySelectorAll("*")) {
        const parent = element.parentElement;
        const parentEffect = parent ? effects.get(parent) ?? { r: 255, g: 255, b: 255, a: 1 } : { r: 255, g: 255, b: 255, a: 1 };
        const style = getComputedStyle(element);
        if (style.display === "none" || style.visibility !== "visible") continue;
        if (Number.parseFloat(style.opacity || "1") < 0.05) continue;
        if (style.clipPath && style.clipPath !== "none") continue;
        const rect = element.getBoundingClientRect();
        if (rect.width <= 2 || rect.height <= 2) continue;
        if (skipTags.has(element.tagName)) continue;
        elements += 1;

        const background = toColor(style.backgroundColor);
        const image = style.backgroundImage ?? "none";
        const gradient = image.includes("gradient");
        const imageUrl = image.includes("url(");
        const paintedColor = background !== null && background.a > 0.02;
        const candidates = [];

        let effect = parentEffect;
        if (paintedColor) {
            painted += 1;
            effect = over(background, parentEffect);
            candidates.push({ color: effect, source: "background-color" });
        }
        if (gradient) {
            painted += 1;
            const stops = [];
            const matches = image.match(/rgba?\([^)]+\)|color\(srgb[^)]+\)/g) ?? [];
            for (const match of matches) {
                const stop = toColor(match);
                if (stop !== null && stop.a > 0.02) stops.push(stop);
            }
            for (const stop of stops) {
                candidates.push({ color: over(stop, parentEffect), source: "gradient" });
            }
        }
        effects.set(element, effect);

        if (imageUrl) {
            results.push({
                element,
                tag: element.tagName,
                class_list: (element.getAttribute("class") ?? "").trim(),
                color: null,
                source: "image",
            });
            continue;
        }
        if (candidates.length === 0) continue;
        const lightest = candidates.reduce((left, right) =>
            luminance(left.color) >= luminance(right.color) ? left : right,
        );
        if (luminance(lightest.color) > THRESHOLD_LUMINANCE + 0.0005) {
            results.push({
                element,
                tag: element.tagName,
                class_list: (element.getAttribute("class") ?? "").trim(),
                color: toHex(lightest.color),
                rgb: lightest.color,
                source: lightest.source,
                path: pathOf(element),
                area: Math.round(rect.width * rect.height),
            });
        }
    }
    return { rows: results, elements, painted };
}

function describeColor(row) {
    if (row.color === null) return null;
    return `${row.color} (rgb(${Math.round(row.rgb.r)}, ${Math.round(row.rgb.g)}, ${Math.round(row.rgb.b)}))`;
}

function lstar(color) {
    const value = luminance(color);
    return value > 0.008856 ? 116 * value ** (1 / 3) - 16 : 903.3 * value;
}

function matchesAllowlist(row) {
    for (const entry of ALLOWLIST) {
        if (entry.colors !== undefined && row.color !== null && entry.colors.includes(row.color)) {
            return entry;
        }
        if (entry.selector === undefined) continue;
        if (entry.selector === row.tag.toLowerCase()) return entry;
        for (const cls of row.class_list.split(/\s+/).filter(Boolean)) {
            if (entry.selector === `.${cls}`) return entry;
        }
        if (row.class_list.split(/\s+/).filter(Boolean).some((cls) => `.${cls}` === entry.selector)) {
            return entry;
        }
    }
    return null;
}

async function openKnowledgeUpload(page) {
    await page.getByRole("button", { name: "Add knowledge" }).first().click();
    await page.waitForTimeout(300);
    await page.waitForTimeout(300);
    const item = page.locator(".sofa-menu__item", { hasText: /upload/i }).first();
    if ((await item.count()) > 0) await item.click();
    await page.waitForSelector(".sofa-drawer", { timeout: 10_000 });
}

const SCENARIOS = [];

function add(id, variant, url, waitFor, options = {}) {
    SCENARIOS.push({ id, variant, url, waitFor, ...options });
}

add("home-operational", "inicio", `/orgs/${ORG}/inicio`, ".poph-hm-agent", {
    owner: "home assistants avatar",
    scroll: true,
});
add("home-empty", "inicio", `/orgs/${EMPTY_ORG}/inicio`, ".poph-hm-assistant-slot");
add("home-rail-collapsed", "inicio", `/orgs/${ORG}/inicio`, ".poph-navrail--collapsed", {
    rail: "collapsed",
});
add("home-assistant-open", "inicio", `/orgs/${ORG}/inicio`, ".poph-hm-agent", {
    open: async (page) => {
        await page.locator(".poph-navrail__bot").click();
        await page.waitForSelector(".poph-assistant__composer", { timeout: 10_000 });
        await page.waitForSelector(".poph-assistant__field:not([disabled])", { timeout: 10_000 });
        await page.fill(".poph-assistant__field", "Which conversations are waiting for a reply?");
        await page.locator("form.poph-assistant__composer button[type=submit]").click();
        await page.waitForSelector(".poph-assistant__resources", { timeout: 10_000 });
        await page.waitForTimeout(250);
        await page.locator(".poph-assistant__tray-review").click();
        await page.waitForSelector(".poph-assistant__tray-item", { timeout: 10_000 });
    },
});
add("home-account-menu", "inicio", `/orgs/${ORG}/inicio`, ".poph-hm-agent", {
    open: async (page) => {
        await page.locator(".poph-rail-account").click();
        await page.waitForSelector(".sofa-menu", { timeout: 10_000 });
    },
});
add("home-org-menu", "inicio", `/orgs/${ORG}/inicio`, ".poph-hm-agent", {
    open: async (page) => {
        await page.locator(".poph-navrail__company").click();
        await page.waitForSelector(".sofa-menu", { timeout: 10_000 });
    },
});
add("home-search", "inicio", `/orgs/${ORG}/inicio`, ".poph-hm-agent", {
    open: async (page) => {
        await page.locator(".poph-navrail__search input").first().click();
        await page.waitForSelector(".poph-gsearch--panel, .poph-gsearch__list", { timeout: 10_000 });
    },
});

add("inbox-list", "inbox", `/orgs/${ORG}/inbox`, ".poph-conv-item", {
    owner: "icon button",
    scroll: true,
});
add("inbox-list-empty", "inbox", `/orgs/${EMPTY_ORG}/inbox`, ".poph-list-empty");
add("inbox-filter", "inbox", `/orgs/${ORG}/inbox`, ".poph-conv-item", {
    open: async (page) => {
        await page.locator(".poph-inbox-filter__button").click();
        await page.waitForSelector(".poph-inbox-filter__panel", { timeout: 10_000 });
    },
});
add("inbox-empty-hints", "inbox", `/orgs/${EMPTY_ORG}/inbox`, ".poph-list-empty", {
    open: async (page) => {
        await page.locator(".poph-info-trigger").first().click();
        await page.waitForSelector(".poph-info-popover", { timeout: 10_000 });
    },
});
add("inbox-conversation", "inbox-conversation", `/orgs/${ORG}/inbox/conv_1`, ".poph-conv-head", {
    owner: "conversation header labels",
});
add("inbox-conversation-mine", "inbox-conversation", `/orgs/${ORG}/inbox/conv_1?assignee=user_ana`, ".poph-conv-head");
add("inbox-assign", "inbox-conversation", `/orgs/${ORG}/inbox/conv_1`, ".poph-conv-head", {
    owner: "modal",
    open: async (page) => {
        await page.locator(".poph-conv-head__more").click();
        await page.waitForSelector(".sofa-menu__item", { timeout: 10_000 });
        await page.locator(".sofa-menu__item", { hasText: "Assign" }).first().click();
        await page.waitForSelector(".sofa-modal", { timeout: 10_000 });
    },
});
add("internal-list", "inbox-internal", `/orgs/${ORG}/inbox/internal`, ".poph-internal-conv, .poph-inbox-feed, .poph-conv-item");
add(
    "internal-conversation",
    "inbox-internal-conversation",
    `/orgs/${ORG}/inbox/internal/conv_internal`,
    ".poph-internal-conv",
);
add("internal-participants", "inbox-internal-conversation", `/orgs/${ORG}/inbox/internal/conv_internal`, ".poph-internal-conv", {
    open: async (page) => {
        await page.locator("button", { hasText: "Participants" }).first().click();
        await page.waitForSelector(".sofa-drawer", { timeout: 10_000 });
    },
});

add("agents-list", "agents", `/orgs/${ORG}/agents`, ".poph-al-table");
add("agents-empty", "agents", `/orgs/${EMPTY_ORG}/agents`, ".poph-al-empty");
add("agents-menu", "agents", `/orgs/${ORG}/agents`, ".poph-al-table", {
    open: async (page) => {
        await page.locator(".poph-al-table .sofa-menu button, .poph-al-table .sofa-icon-button").first().click();
        await page.waitForSelector(".sofa-menu", { timeout: 10_000 });
    },
});
add("agent-new-1", "agents-new", `/orgs/${ORG}/agents/new`, ".poph-wz-card");
add("agent-new-2", "agents-new", `/orgs/${ORG}/agents/new`, ".poph-wz-card", {
    open: async (page) => {
        await page.fill(".poph-wz-step--identity .sofa-input", "Bia Support");
        await page.selectOption(".poph-wz-step--identity .sofa-select", "dep_recepcao");
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-tpl", { timeout: 10_000 });
    },
});
add("agent-new-3", "agents-new", `/orgs/${ORG}/agents/new`, ".poph-wz-card", {
    open: async (page) => {
        await page.fill(".poph-wz-step--identity .sofa-input", "Bia Support");
        await page.selectOption(".poph-wz-step--identity .sofa-select", "dep_recepcao");
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-tpl", { timeout: 10_000 });
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-group", { timeout: 10_000 });
    },
});
add("agent-new-4", "agents-new", `/orgs/${ORG}/agents/new`, ".poph-wz-card", {
    open: async (page) => {
        await page.fill(".poph-wz-step--identity .sofa-input", "Bia Support");
        await page.selectOption(".poph-wz-step--identity .sofa-select", "dep_recepcao");
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-tpl", { timeout: 10_000 });
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-group", { timeout: 10_000 });
        await page.locator(".poph-wz__next").click();
        await page.waitForSelector(".poph-wz-review", { timeout: 10_000 });
    },
});
add("agent-menu", "agent-instructions", `/orgs/${ORG}/agents/ag_bia/instructions`, ".poph-sp__card", {
    open: async (page) => {
        await page.locator(".poph-ag__more").click();
        await page.waitForSelector(".sofa-menu", { timeout: 10_000 });
    },
});
add("agent-instructions", "agent-instructions", `/orgs/${ORG}/agents/ag_bia/instructions`, ".poph-sp__card", {
    owner: "subtle button and icon button",
});
add("agent-knowledge", "agent-knowledge-base", `/orgs/${ORG}/agents/ag_bia/knowledge-base`, ".poph-knw__detail");
add("agent-knowledge-upload", "agent-knowledge-base", `/orgs/${ORG}/agents/ag_bia/knowledge-base`, ".poph-knw__detail", {
    open: openKnowledgeUpload,
});
add("agent-service", "agent-service", `/orgs/${ORG}/agents/ag_bia/atendimento`, ".poph-svc__handoff");
add("agent-service-department", "agent-service", `/orgs/${ORG}/agents/ag_bia/atendimento`, ".poph-svc__handoff", {
    open: async (page) => {
        await page.locator(".poph-navrail__section-create").click();
        await page.waitForSelector(".sofa-modal", { timeout: 10_000 });
    },
});
add("agent-files", "agent-files", `/orgs/${ORG}/agents/ag_bia/files`, ".poph-files__card");
add("agent-files-upload", "agent-files", `/orgs/${ORG}/agents/ag_bia/files`, ".poph-files__card", {
    open: async (page) => {
        await page.getByRole("button", { name: /upload/i }).first().click();
        await page.waitForSelector(".sofa-modal", { timeout: 10_000 });
    },
});
add("agent-test", "agent-test-chat", `/orgs/${ORG}/agents/ag_bia/test-chat`, ".poph-tst__bubble--agent");
add("agent-test-empty", "agent-test-chat", `/orgs/${ORG}/agents/ag_leo/test-chat`, ".poph-tst__list-empty");
add("agent-advanced", "agent-advanced", `/orgs/${ORG}/agents/ag_bia/avancado`, ".poph-av__gate");

add("catalog-products", "products", `/orgs/${ORG}/products`, ".poph-cat-table");
add("catalog-products-empty", "products", `/orgs/${EMPTY_ORG}/products`, ".poph-cat-state");
add("catalog-product-drawer", "products", `/orgs/${ORG}/products`, ".poph-cat-table", {
    owner: "catalog drawer",
    open: async (page) => {
        await page.locator(".poph-cat-table .sofa-table__row").first().click();
        await page.waitForSelector(".poph-cat-drawer", { timeout: 10_000 });
    },
});
add("catalog-menu", "products", `/orgs/${ORG}/products`, ".poph-cat-table", {
    open: async (page) => {
        await page.locator(".poph-cat-actions button").last().click();
        await page.waitForSelector(".sofa-menu", { timeout: 10_000 });
    },
});
add("catalog-categories", "product-categories", `/orgs/${ORG}/products/categories`, ".poph-cat-table");
add("catalog-categories-empty", "product-categories", `/orgs/${EMPTY_ORG}/products/categories`, ".poph-cat-state");
add("catalog-category-drawer", "product-categories", `/orgs/${ORG}/products/categories`, ".poph-cat-table", {
    open: async (page) => {
        await page.locator(".poph-cat-table .sofa-table__row").first().click();
        await page.waitForSelector(".poph-cat-drawer", { timeout: 10_000 });
    },
});

add("knowledge", "knowledge", `/orgs/${ORG}/knowledge`, ".poph-klib-detail");
add("knowledge-table", "knowledge", `/orgs/${ORG}/knowledge`, ".poph-klib-detail", {
    open: async (page) => {
        await page.locator(".poph-klib-view__btn", { hasText: "Table" }).click();
        await page.waitForSelector(".poph-klib-table .sofa-table__th", { timeout: 10_000 });
    },
});
add("knowledge-empty", "knowledge", `/orgs/${EMPTY_ORG}/knowledge`, ".poph-klib-empty");
add("knowledge-upload", "knowledge", `/orgs/${ORG}/knowledge`, ".poph-klib-detail", {
    open: openKnowledgeUpload,
});

add("company-data", "company-data", `/orgs/${ORG}/empresa/dados`, ".poph-co-panel", { mode: "advanced" });
add("company-ai", "company-ai", `/orgs/${ORG}/empresa/ia`, ".poph-co-ai__use");
add("company-access", "company-access", `/orgs/${ORG}/empresa/acesso`, ".poph-co-panel");
add("company-backup", "company-backup", `/orgs/${ORG}/empresa/backup`, ".poph-co-panel");
add("companies", "companies", "/empresas", ".poph-cos-table");
add("team", "team", `/orgs/${ORG}/equipe`, ".poph-team-table .sofa-table__row", { mode: "advanced" });
add("channels", "channels", `/orgs/${ORG}/channels`, ".poph-ch-card");
add("whatsapp-connect", "whatsapp-connect", `/orgs/${ORG}/channels/whatsapp/connect`, ".poph-ch-wiz__agent");
add("whatsapp-qr", "whatsapp-connect", `/orgs/${ORG}/channels/whatsapp/connect?passo=2&agente=ag_bia`, ".poph-ch-wiz__qr-box", {
    disconnected: true,
});
add("element", "element", `/orgs/${ORG}/channels/element`, ".poph-ch-el__table");
add("help", "help", `/orgs/${ORG}/ajuda`, ".poph-interim__shortcut", { mode: "advanced" });
add("diagnostics", "diagnostics", `/orgs/${ORG}/diagnostico`, ".poph-dg-check", { mode: "advanced" });

add("auth-login", "login", "/login", ".poph-auth__title", { anonymous: true });
add("auth-token", "login-token", "/login/token", ".poph-auth__title", { anonymous: true });
add("auth-signup", "signup", "/signup", ".poph-auth__title", { anonymous: true });
add("auth-forgot", "password-forgot", "/password/forgot", ".poph-auth__title", { anonymous: true });
add("auth-reset", "password-reset", "/password/reset?token=proof-token", ".poph-auth__title", {
    anonymous: true,
});

const SKIPPED_NARROW = new Set(["auth-login-mobile", "auth-signup-mobile", "auth-reset-mobile"]);
const SKIPPED_WAVE = new Set(["mobile-inbox-list", "mobile-inbox-conversation", "mobile-internal-conversation"]);

async function runScenario(browser, scenario) {
    const opened = scenario.anonymous
        ? await openAnonymousPage(browser, { theme: "light", viewport: { width: 1920, height: 1080 } })
        : await openSessionPage(browser, {
              theme: "light",
              viewport: { width: 1920, height: 1080 },
              rail: scenario.rail ?? "expanded",
          });
    const page = opened.page;
    if (scenario.disconnected === true) {
        setIntegrations({
            ag_bia: [
                {
                    id: "int_bia",
                    kind: "whatsapp",
                    status: "active",
                    connection_state: "disconnected",
                    version: 1,
                    has_secret: false,
                    configuration: null,
                },
            ],
        });
    }
    if (scenario.mode !== undefined) {
        await page.addInitScript(
            ({ mode }) => localStorage.setItem("poph-console.mode", mode),
            { mode: scenario.mode },
        );
    }
    const result = {
        id: scenario.id,
        variant: scenario.variant,
        path: scenario.url,
        ok: false,
        error: null,
        elements: 0,
        painted: 0,
        violations: [],
        allowlisted: [],
        shot: null,
    };
    try {
        await page.goto(`${ARGS.baseUrl}${scenario.url}`, {
            waitUntil: scenario.waitUntil ?? "domcontentloaded",
            timeout: 30_000,
        });
        if (scenario.waitFor !== undefined) {
            await page.waitForSelector(scenario.waitFor, { timeout: 20_000 });
        }
        if (scenario.open !== undefined) {
            await scenario.open(page);
        }
        await page.waitForTimeout(300);
        await stabilize(page);
        const collected = await page.evaluate(auditPage);
        result.elements = collected.elements;
        result.painted = collected.painted;
        const seen = new Set();
        for (const row of collected.rows) {
            if (row.color === null) {
                const entry = matchesAllowlist(row);
                if (entry === null) continue;
                const key = `${row.path}|image|${entry.reason}`;
                if (seen.has(key)) continue;
                seen.add(key);
                result.allowlisted.push({
                    view: scenario.id,
                    selector: row.path,
                    class_list: row.class_list,
                    reason: entry.reason,
                    source: row.source,
                });
                continue;
            }
            const entry = matchesAllowlist(row);
            const key = `${row.path}|${row.color}`;
            if (seen.has(key)) continue;
            seen.add(key);
            const role = roleFor(row.class_list);
            const violation = {
                view: scenario.id,
                variant: scenario.variant,
                selector: row.path,
                class_list: row.class_list,
                tag: row.tag,
                old: describeColor(row),
                hex: row.color,
                rgb: `rgb(${Math.round(row.rgb.r)}, ${Math.round(row.rgb.g)}, ${Math.round(row.rgb.b)})`,
                lstar: Number(lstar(row.rgb).toFixed(1)),
                source: row.source,
                area: row.area,
                role,
                new: PALETTE[role] ?? PALETTE.card,
            };
            if (entry !== null) {
                result.allowlisted.push({
                    view: scenario.id,
                    selector: row.path,
                    class_list: row.class_list,
                    color: row.color,
                    reason: entry.reason,
                    source: row.source,
                });
                continue;
            }
            result.violations.push(violation);
        }
        const shotPath = path.join(ARGS.out, "shots", `${scenario.id}.png`);
        mkdirSync(path.dirname(shotPath), { recursive: true });
        await page.screenshot({ path: shotPath });
        result.shot = `shots/${scenario.id}.png`;
        result.ok = true;
    } catch (error) {
        result.error = error instanceof Error ? error.message.split("\n")[0] : String(error);
    } finally {
        if (scenario.disconnected === true) setIntegrations({});
        await opened.context.close();
    }
    return result;
}

function markdown(report) {
    const lines = [];
    lines.push("# Claro V2 light audit");
    lines.push("");
    lines.push(`Generated at ${report.generated_at} from ${report.git.head ?? "unknown"}.`);
    lines.push("");
    lines.push(
        `Threshold: no painted background lighter than ${THRESHOLD.hex} (L* ${THRESHOLD.lstar}) in the light theme.`,
    );
    lines.push("");
    lines.push("## Totals");
    lines.push("");
    lines.push(`- Scenarios: ${report.totals.scenarios}`);
    lines.push(`- Variants: ${report.coverage.variants_covered}/${report.coverage.variants}`);
    lines.push(`- Elements inspected: ${report.totals.elements}`);
    lines.push(`- Painted surfaces: ${report.totals.painted}`);
    lines.push(`- Violations: ${report.totals.violations}`);
    lines.push(`- Allowlisted: ${report.totals.allowlisted}`);
    lines.push("");
    lines.push("## Violations");
    lines.push("");
    lines.push("| View | Selector | Class list | Old color | Role | New color |");
    lines.push("| --- | --- | --- | --- | --- | --- |");
    for (const row of report.violations) {
        lines.push(
            `| ${row.view} | \`${row.selector}\` | \`${row.class_list}\` | ${row.old} | ${row.role} | ${row.new} |`,
        );
    }
    if (report.violations.length === 0) {
        lines.push("| — | — | — | — | — | — |");
    }
    lines.push("");
    lines.push("## Allowlist");
    lines.push("");
    lines.push("| Selector | Reason | Rows |");
    lines.push("| --- | --- | --- |");
    for (const entry of ALLOWLIST) {
        const count = report.allowlisted.filter((row) => row.reason === entry.reason).length;
        const selector = entry.selector ?? entry.colors.join(", ");
        lines.push(`| \`${selector}\` | ${entry.reason} | ${count} |`);
    }
    lines.push("");
    lines.push("## Coverage");
    lines.push("");
    lines.push("| Variant | Scenarios |");
    lines.push("| --- | --- |");
    for (const variant of VARIANTS) {
        const ids = report.scenarios.filter((row) => row.variant === variant.id).map((row) => row.id);
        lines.push(`| ${variant.id} | ${ids.join(", ") || "—"} |`);
    }
    lines.push("");
    lines.push("## Reproduce");
    lines.push("");
    lines.push("```sh");
    lines.push("pnpm --dir console install --frozen-lockfile");
    lines.push("pnpm --dir console dev");
    lines.push("node console/scripts/claro-v2-light-audit.mjs --out <dir>");
    lines.push("```");
    lines.push("");
    return `${lines.join("\n")}\n`;
}

async function main() {
    mkdirSync(path.join(ARGS.out, "shots"), { recursive: true });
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

    const selected =
        ARGS.only === ""
            ? SCENARIOS
            : SCENARIOS.filter((scenario) => scenario.id === ARGS.only || scenario.variant === ARGS.only);
    const results = [];
    for (const scenario of selected) {
        const result = await runScenario(browser, scenario);
        results.push(result);
        process.stdout.write(
            `${result.ok ? "ok" : "error"} ${result.id}: ${result.elements} elements, ${result.violations.length} violations${result.error ? ` (${result.error})` : ""}\n`,
        );
    }
    await browser.close();

    const violations = results.flatMap((result) => result.violations);
    const covered = new Set(results.map((result) => result.variant));
    const missing = VARIANTS.filter((variant) => !covered.has(variant.id)).map((variant) => variant.id);
    const report = {
        task: "CLARO-07",
        tag: ARGS.tag,
        generated_at: new Date().toISOString(),
        base_url: ARGS.baseUrl,
        git: {
            head: gitValue(["rev-parse", "HEAD"]),
            status: gitValue(["status", "--porcelain"]),
        },
        theme: "light",
        viewport: { width: 1920, height: 1080 },
        threshold: THRESHOLD,
        palette: PALETTE,
        allowlist: ALLOWLIST,
        coverage: {
            variants: VARIANTS.length,
            variants_covered: VARIANTS.length - missing.length,
            missing_variants: missing,
            skipped_views: [...SKIPPED_NARROW, ...SKIPPED_WAVE],
        },
        scenarios: results,
        violations,
        allowlisted: results.flatMap((result) => result.allowlisted),
        owner_examples: selected
            .filter((scenario) => scenario.owner !== undefined)
            .map((scenario) => ({ label: scenario.owner, view: scenario.id, shot: `shots/${scenario.id}.png` })),
        totals: {
            scenarios: results.length,
            scenarios_ok: results.filter((result) => result.ok).length,
            elements: results.reduce((sum, result) => sum + result.elements, 0),
            painted: results.reduce((sum, result) => sum + result.painted, 0),
            violations: violations.length,
            allowlisted: results.reduce((sum, result) => sum + result.allowlisted.length, 0),
            views_with_violations: new Set(violations.map((row) => row.view)).size,
        },
    };
    report.ok = violations.length === 0 && missing.length === 0;
    await writeFile(path.join(ARGS.out, "audit.json"), `${JSON.stringify(report, null, 2)}\n`);
    await writeFile(path.join(ARGS.out, "audit.md"), markdown(report));

    process.stdout.write(
        `scenarios: ${report.totals.scenarios} (${report.totals.scenarios_ok} ok), elements: ${report.totals.elements}, painted: ${report.totals.painted}\n`,
    );
    process.stdout.write(
        `violations: ${report.totals.violations} across ${report.totals.views_with_violations} views; allowlisted: ${report.totals.allowlisted}\n`,
    );
    for (const row of violations.slice(0, 400)) {
        process.stdout.write(
            `  ${row.view} ${row.selector} [${row.class_list}] ${row.old} -> ${row.role} ${row.new}\n`,
        );
    }
    if (report.coverage.missing_variants.length > 0) {
        process.stdout.write(`missing variants: ${report.coverage.missing_variants.join(", ")}\n`);
    }
    const failed = results.filter((result) => !result.ok);
    for (const result of failed) {
        process.stdout.write(`  scenario ${result.id}: ${result.error}\n`);
    }
    process.stdout.write(`evidence written to ${ARGS.out}\n`);
    if (!report.ok) process.exitCode = 1;
}

await main();
