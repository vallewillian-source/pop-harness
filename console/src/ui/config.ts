export type UiHelpConfig = {
    text: string;
    url: string;
};

export type UiLinkConfig = {
    label: string;
    url: string;
};

export type UiThemeConfig = Record<string, string>;

export type UiModuleConfig = {
    id: string;
    route: string;
    label: Record<string, string>;
    icon: string;
    assets: string;
    api: string;
    credential: "session";
    section?: "management";
};

export const UI_MODULE_ICONS: readonly string[] = [
    "alert-circle",
    "alert-triangle",
    "arrow-left",
    "arrow-right",
    "bar-chart",
    "bell",
    "bot",
    "building",
    "calendar",
    "check",
    "check-circle",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "clock",
    "close",
    "copy",
    "database",
    "download",
    "external-link",
    "eye",
    "eye-off",
    "file",
    "filter",
    "folder",
    "gear",
    "grid",
    "info",
    "key",
    "link",
    "list",
    "lock",
    "log-out",
    "mail",
    "map-pin",
    "message",
    "minus",
    "more-horizontal",
    "pause",
    "pencil",
    "phone",
    "play",
    "plus",
    "refresh",
    "search",
    "send",
    "shield",
    "sliders",
    "sort-asc",
    "sort-desc",
    "star",
    "tag",
    "trash",
    "upload",
    "user",
    "users",
    "workflow",
    "x-circle",
];

export const UI_MODULE_RESERVED_ROUTES: readonly string[] = [
    "inicio",
    "empresa",
    "knowledge",
    "inbox",
    "channels",
    "contacts",
    "ajuda",
    "departamentos",
    "usuarios",
    "structure",
    "equipe",
    "products",
    "operacao",
    "diagnostico",
    "matrix",
    "agents",
    "flows",
];

export const UI_MODULE_RESERVED_API_SEGMENTS: readonly string[] = [
    "orgs",
    "auth",
    "internal",
    "ui",
    "pop-flow",
];

export const UI_MODULE_RESERVED_ASSET_SEGMENTS: readonly string[] = ["pop-flow"];

export type AuthMode = "token" | "external" | "token+external";

export type UiConfig = {
    product_name: string;
    logo_url: string;
    login_url: string;
    plans_url: string;
    return_param: string;
    token_param: string;
    help: UiHelpConfig;
    theme: UiThemeConfig;
    links: UiLinkConfig[];
    auth_mode: AuthMode;
    pop_auth: boolean;
    pop_flow: boolean;
    pop_flow_section?: "management";
    pop_flow_label?: Record<string, string>;
    default_locale: string;
    max_file_bytes: number;
    modules: UiModuleConfig[];
};

const UI_CONFIG_ENDPOINT = "/admin/v1/ui-config";
const UI_CONFIG_TIMEOUT_MS = 3000;

export const DEFAULT_UI_CONFIG: UiConfig = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    plans_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "token",
    pop_auth: false,
    pop_flow: false,
    default_locale: "",
    max_file_bytes: 104_857_600,
    modules: [],
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readString(value: unknown, fallback: string): string {
    return typeof value === "string" ? value : fallback;
}

function readHelp(value: unknown): UiHelpConfig {
    if (!isRecord(value)) return { ...DEFAULT_UI_CONFIG.help };
    return {
        text: readString(value["text"], DEFAULT_UI_CONFIG.help.text),
        url: readString(value["url"], DEFAULT_UI_CONFIG.help.url),
    };
}

function readTheme(value: unknown): UiThemeConfig {
    if (!isRecord(value)) return {};
    const theme: UiThemeConfig = {};
    for (const [name, entry] of Object.entries(value)) {
        if (typeof entry === "string") theme[name] = entry;
    }
    return theme;
}

function readAuthMode(value: unknown): AuthMode {
    return value === "external" || value === "token+external" ? value : "token";
}

function readFlag(value: unknown): boolean {
    return value === true;
}

function readPopFlowSection(value: unknown): "management" | undefined {
    return value === "management" ? "management" : undefined;
}

function readPopFlowLabel(value: unknown): Record<string, string> | undefined {
    if (!isRecord(value)) return undefined;
    const label: Record<string, string> = {};
    for (const [locale, text] of Object.entries(value)) {
        if (locale !== "en-US" && locale !== "pt-BR") return undefined;
        if (typeof text !== "string") return undefined;
        if (text.trim() === "" || [...text].length > 80) return undefined;
        label[locale] = text;
    }
    return label;
}

function readDefaultLocale(value: unknown): string {
    return value === "pt-BR" || value === "en-US" ? value : "";
}

function readMaxFileBytes(value: unknown): number {
    if (typeof value !== "number" || !Number.isSafeInteger(value) || value <= 0) {
        return DEFAULT_UI_CONFIG.max_file_bytes;
    }
    return value;
}

function readLinks(value: unknown): UiLinkConfig[] {
    if (!Array.isArray(value)) return [];
    const links: UiLinkConfig[] = [];
    for (const entry of value) {
        if (!isRecord(entry)) continue;
        const label = entry["label"];
        const url = entry["url"];
        if (typeof label === "string" && typeof url === "string") {
            links.push({ label, url });
        }
    }
    return links;
}

const UI_MODULE_ICON_SET = new Set<string>(UI_MODULE_ICONS);
const UI_MODULE_SLUG = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/;

function validModuleSlug(value: string): boolean {
    return value.length <= 64 && UI_MODULE_SLUG.test(value);
}

function moduleSlugFromPrefix(value: string, prefix: string): string | null {
    if (!value.startsWith(prefix) || !value.endsWith("/")) return null;
    const slug = value.slice(prefix.length, -1);
    return validModuleSlug(slug) ? slug : null;
}

function readModuleLabel(value: unknown): Record<string, string> | null {
    if (!isRecord(value)) return null;
    const label: Record<string, string> = {};
    for (const [locale, text] of Object.entries(value)) {
        if (locale !== "en-US" && locale !== "pt-BR") return null;
        if (typeof text !== "string") return null;
        if (text.trim() === "" || [...text].length > 80) return null;
        label[locale] = text;
    }
    return label["en-US"] === undefined ? null : label;
}

type SeenModules = {
    ids: Set<string>;
    routes: Set<string>;
    assets: string[];
    apis: string[];
};

function readModule(
    entry: unknown,
    seen: SeenModules,
): { module: UiModuleConfig } | { reason: string } {
    if (!isRecord(entry)) return { reason: "entry is not an object" };
    const id = entry["id"];
    if (typeof id !== "string" || !validModuleSlug(id)) {
        return { reason: "id must be a slug starting with a letter" };
    }
    if (seen.ids.has(id)) return { reason: `duplicate id ${id}` };
    const route = entry["route"];
    if (typeof route !== "string" || !validModuleSlug(route)) {
        return { reason: "route must be one slug segment starting with a letter" };
    }
    if (UI_MODULE_RESERVED_ROUTES.includes(route)) {
        return { reason: `route ${route} is a built-in Console segment` };
    }
    if (seen.routes.has(route)) return { reason: `duplicate route ${route}` };
    const label = readModuleLabel(entry["label"]);
    if (label === null) {
        return { reason: "label must carry a non-empty en-US entry" };
    }
    const icon = entry["icon"];
    if (typeof icon !== "string" || !UI_MODULE_ICON_SET.has(icon)) {
        return { reason: "icon is not a SofaUI icon name" };
    }
    const assets = entry["assets"];
    if (typeof assets !== "string") return { reason: "assets must be a /_<slug>/ prefix" };
    const assetSlug = moduleSlugFromPrefix(assets, "/_");
    if (assetSlug === null) return { reason: "assets must be a /_<slug>/ prefix" };
    if (UI_MODULE_RESERVED_ASSET_SEGMENTS.includes(assetSlug)) {
        return { reason: `assets ${assets} overlaps a Harness-owned prefix` };
    }
    const api = entry["api"];
    if (typeof api !== "string") return { reason: "api must be a /v1/<slug>/ prefix" };
    const apiSlug = moduleSlugFromPrefix(api, "/v1/");
    if (apiSlug === null) return { reason: "api must be a /v1/<slug>/ prefix" };
    if (UI_MODULE_RESERVED_API_SEGMENTS.includes(apiSlug)) {
        return { reason: `api ${api} overlaps a Harness-owned prefix` };
    }
    const credential = entry["credential"];
    if (credential !== undefined && credential !== "session") {
        return { reason: "credential only accepts session" };
    }
    const section = entry["section"];
    if (section !== undefined && section !== "management") {
        return { reason: "section only accepts management" };
    }
    if (
        seen.assets.some(
            (other) => assets === other || assets.startsWith(other) || other.startsWith(assets),
        )
    ) {
        return { reason: `assets ${assets} overlaps another module` };
    }
    if (
        seen.apis.some(
            (other) => api === other || api.startsWith(other) || other.startsWith(api),
        )
    ) {
        return { reason: `api ${api} overlaps another module` };
    }
    seen.ids.add(id);
    seen.routes.add(route);
    seen.assets.push(assets);
    seen.apis.push(api);
    return {
        module: {
            id,
            route,
            label,
            icon,
            assets,
            api,
            credential: "session",
            ...(section === "management" ? { section } : {}),
        },
    };
}

function readModules(value: unknown): UiModuleConfig[] {
    if (value === undefined) return [];
    if (!Array.isArray(value)) {
        console.warn("Ignoring invalid UI modules: expected an array of module entries");
        return [];
    }
    const seen: SeenModules = {
        ids: new Set<string>(),
        routes: new Set<string>(),
        assets: [],
        apis: [],
    };
    const modules: UiModuleConfig[] = [];
    value.forEach((entry, index) => {
        const parsed = readModule(entry, seen);
        if ("module" in parsed) {
            modules.push(parsed.module);
        } else {
            console.warn(
                `Dropping invalid UI module at index ${index}: ${parsed.reason}`,
            );
        }
    });
    return modules;
}

export function parseUiConfig(value: unknown): UiConfig {
    if (!isRecord(value)) {
        return {
            ...DEFAULT_UI_CONFIG,
            help: { ...DEFAULT_UI_CONFIG.help },
            theme: {},
            links: [],
            auth_mode: DEFAULT_UI_CONFIG.auth_mode,
            pop_auth: DEFAULT_UI_CONFIG.pop_auth,
            pop_flow: DEFAULT_UI_CONFIG.pop_flow,
            default_locale: DEFAULT_UI_CONFIG.default_locale,
            max_file_bytes: DEFAULT_UI_CONFIG.max_file_bytes,
            modules: [],
        };
    }
    return {
        product_name: readString(value["product_name"], DEFAULT_UI_CONFIG.product_name),
        logo_url: readString(value["logo_url"], DEFAULT_UI_CONFIG.logo_url),
        login_url: readString(value["login_url"], DEFAULT_UI_CONFIG.login_url),
        plans_url: readString(value["plans_url"], DEFAULT_UI_CONFIG.plans_url),
        return_param: readString(value["return_param"], DEFAULT_UI_CONFIG.return_param),
        token_param: readString(value["token_param"], DEFAULT_UI_CONFIG.token_param),
        help: readHelp(value["help"]),
        theme: readTheme(value["theme"]),
        links: readLinks(value["links"]),
        auth_mode: readAuthMode(value["auth_mode"]),
        pop_auth: readFlag(value["pop_auth"]),
        pop_flow: readFlag(value["pop_flow"]),
        pop_flow_section: readPopFlowSection(value["pop_flow_section"]),
        pop_flow_label: readPopFlowLabel(value["pop_flow_label"]),
        default_locale: readDefaultLocale(value["default_locale"]),
        max_file_bytes: readMaxFileBytes(value["max_file_bytes"]),
        modules: readModules(value["modules"]),
    };
}

export async function loadUiConfig(fetcher: typeof fetch = fetch): Promise<UiConfig> {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => {
            controller.abort();
            reject(new Error("UI config request timed out"));
        }, UI_CONFIG_TIMEOUT_MS);
    });
    try {
        const response = await Promise.race([
            fetcher(UI_CONFIG_ENDPOINT, {
                method: "GET",
                headers: { Accept: "application/json" },
                signal: controller.signal,
            }),
            timeout,
        ]);
        if (!response.ok) return parseUiConfig(undefined);
        const body: unknown = await response.json();
        return parseUiConfig(body);
    } catch {
        return parseUiConfig(undefined);
    } finally {
        if (timer !== undefined) clearTimeout(timer);
    }
}
