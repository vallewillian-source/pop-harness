export type UiHelpConfig = {
    text: string;
    url: string;
};

export type UiLinkConfig = {
    label: string;
    url: string;
};

export type UiThemeConfig = Record<string, string>;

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
    default_locale: string;
    max_file_bytes: number;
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
    max_file_bytes: 20_971_520,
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
        default_locale: readDefaultLocale(value["default_locale"]),
        max_file_bytes: readMaxFileBytes(value["max_file_bytes"]),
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
