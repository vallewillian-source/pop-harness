import { afterEach, describe, expect, it, vi } from "vitest";
import {
    DEFAULT_UI_CONFIG,
    loadUiConfig,
    parseUiConfig,
    type UiConfig,
} from "./config";

const FULL: UiConfig = {
    product_name: "Acme Ops",
    logo_url: "https://example.com/logo.svg",
    login_url: "https://example.com/login",
    plans_url: "https://example.com/plans",
    return_param: "next",
    token_param: "access",
    help: { text: "Need help?", url: "https://example.com/help" },
    theme: { accent: "#123456", surface: "#101010" },
    links: [
        { label: "Plan and billing", url: "https://example.com/billing" },
        { label: "Status", url: "https://example.com/status" },
    ],
    auth_mode: "external",
    pop_auth: true,
    pop_flow: true,
    pop_flow_section: "management",
    pop_flow_label: { "en-US": "Example Flows", "pt-BR": "Exemplo" },
    default_locale: "pt-BR",
    max_file_bytes: 10_000_000,
    modules: [
        {
            id: "example-module",
            route: "example",
            label: { "en-US": "Example", "pt-BR": "Exemplo" },
            icon: "grid",
            assets: "/_example-module/",
            api: "/v1/example-module/",
            credential: "session",
            section: "management",
        },
    ],
};

function validModule(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return {
        id: "example-module",
        route: "example",
        label: { "en-US": "Example", "pt-BR": "Exemplo" },
        icon: "grid",
        assets: "/_example-module/",
        api: "/v1/example-module/",
        credential: "session",
        ...overrides,
    };
}

afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
    vi.restoreAllMocks();
});

describe("parseUiConfig", () => {
    it("returns the defaults for a value that is not an object", () => {
        expect(parseUiConfig(null)).toEqual(DEFAULT_UI_CONFIG);
        expect(parseUiConfig(undefined)).toEqual(DEFAULT_UI_CONFIG);
        expect(parseUiConfig("text")).toEqual(DEFAULT_UI_CONFIG);
        expect(parseUiConfig([])).toEqual(DEFAULT_UI_CONFIG);
    });

    it("accepts the full shape", () => {
        expect(parseUiConfig(FULL)).toEqual(FULL);
    });

    it("merges a partial body over the defaults", () => {
        expect(parseUiConfig({ product_name: "Acme Ops" })).toEqual({
            ...DEFAULT_UI_CONFIG,
            product_name: "Acme Ops",
        });
    });

    it("keeps the server login parameter defaults for a missing body", () => {
        const config = parseUiConfig({});

        expect(config.return_param).toBe("return_to");
        expect(config.token_param).toBe("token");
    });

    it("keeps the default for a missing help field", () => {
        expect(parseUiConfig({ help: { text: "Need help?" } })).toEqual({
            ...DEFAULT_UI_CONFIG,
            help: { text: "Need help?", url: "" },
        });
    });

    it("keeps the account flag off unless the server sends it as true", () => {
        expect(parseUiConfig({ pop_auth: true }).pop_auth).toBe(true);
        expect(parseUiConfig({ pop_auth: false }).pop_auth).toBe(false);
        expect(parseUiConfig({ pop_auth: "true" }).pop_auth).toBe(false);
        expect(parseUiConfig({}).pop_auth).toBe(false);
    });

    it("keeps only a valid default locale and treats any other value as unset", () => {
        expect(parseUiConfig({ default_locale: "pt-BR" }).default_locale).toBe("pt-BR");
        expect(parseUiConfig({ default_locale: "en-US" }).default_locale).toBe("en-US");
        expect(parseUiConfig({ default_locale: "fr-FR" }).default_locale).toBe("");
        expect(parseUiConfig({ default_locale: "pt" }).default_locale).toBe("");
        expect(parseUiConfig({ default_locale: "" }).default_locale).toBe("");
        expect(parseUiConfig({ default_locale: 7 }).default_locale).toBe("");
        expect(parseUiConfig({}).default_locale).toBe("");
    });

    it("keeps the POP Flow flag off unless the server sends it as true", () => {
        expect(parseUiConfig({ pop_flow: true }).pop_flow).toBe(true);
        expect(parseUiConfig({ pop_flow: false }).pop_flow).toBe(false);
        expect(parseUiConfig({ pop_flow: "true" }).pop_flow).toBe(false);
        expect(parseUiConfig({}).pop_flow).toBe(false);
    });

    it("keeps a valid POP Flow section and label override", () => {
        const config = parseUiConfig({
            pop_flow_section: "management",
            pop_flow_label: { "en-US": "Example Flows", "pt-BR": "Exemplo" },
        });
        expect(config.pop_flow_section).toBe("management");
        expect(config.pop_flow_label).toEqual({
            "en-US": "Example Flows",
            "pt-BR": "Exemplo",
        });
        expect(
            parseUiConfig({ pop_flow_label: { "pt-BR": "Exemplo" } }).pop_flow_label,
        ).toEqual({ "pt-BR": "Exemplo" });
        expect(parseUiConfig({ pop_flow_label: {} }).pop_flow_label).toEqual({});
    });

    it("ignores an invalid POP Flow section and keeps the default placement", () => {
        expect(parseUiConfig({}).pop_flow_section).toBeUndefined();
        expect(parseUiConfig({ pop_flow_section: "management" }).pop_flow_section).toBe(
            "management",
        );
        expect(parseUiConfig({ pop_flow_section: "top" }).pop_flow_section).toBeUndefined();
        expect(parseUiConfig({ pop_flow_section: "" }).pop_flow_section).toBeUndefined();
        expect(parseUiConfig({ pop_flow_section: 3 }).pop_flow_section).toBeUndefined();
        expect(parseUiConfig({ pop_flow_section: null }).pop_flow_section).toBeUndefined();
    });

    it("ignores an invalid POP Flow label override as a whole", () => {
        expect(parseUiConfig({}).pop_flow_label).toBeUndefined();
        expect(parseUiConfig({ pop_flow_label: "Example Flows" }).pop_flow_label).toBeUndefined();
        expect(
            parseUiConfig({ pop_flow_label: { "fr-FR": "Exemple" } }).pop_flow_label,
        ).toBeUndefined();
        expect(
            parseUiConfig({ pop_flow_label: { "en-US": "" } }).pop_flow_label,
        ).toBeUndefined();
        expect(
            parseUiConfig({ pop_flow_label: { "en-US": "   " } }).pop_flow_label,
        ).toBeUndefined();
        expect(
            parseUiConfig({ pop_flow_label: { "en-US": 7 } }).pop_flow_label,
        ).toBeUndefined();
        expect(
            parseUiConfig({ pop_flow_label: { "en-US": "x".repeat(81) } }).pop_flow_label,
        ).toBeUndefined();
        expect(
            parseUiConfig({
                pop_flow_label: { "en-US": "Example Flows", "pt-BR": "" },
            }).pop_flow_label,
        ).toBeUndefined();
    });

    it("reads max_file_bytes and falls back to the default for invalid values", () => {
        expect(parseUiConfig({ max_file_bytes: 104_857_600 }).max_file_bytes).toBe(104_857_600);
        expect(parseUiConfig({}).max_file_bytes).toBe(104_857_600);
        expect(parseUiConfig({ max_file_bytes: 0 }).max_file_bytes).toBe(104_857_600);
        expect(parseUiConfig({ max_file_bytes: -5 }).max_file_bytes).toBe(104_857_600);
        expect(parseUiConfig({ max_file_bytes: 1.5 }).max_file_bytes).toBe(104_857_600);
        expect(parseUiConfig({ max_file_bytes: "100" }).max_file_bytes).toBe(104_857_600);
    });

    it("ignores wrongly typed fields and keeps valid ones", () => {
        expect(
            parseUiConfig({
                product_name: 7,
                logo_url: false,
                login_url: null,
                return_param: 1,
                token_param: [],
                help: { text: 3, url: true },
                theme: { accent: "#ffffff", surface: 5 },
                links: [
                    { label: "Docs", url: 1 },
                    { label: 2, url: "https://example.com/status" },
                    "not a link",
                    { label: "Status", url: "https://example.com/status" },
                ],
            }),
        ).toEqual({
            ...DEFAULT_UI_CONFIG,
            help: { text: "", url: "" },
            theme: { accent: "#ffffff" },
            links: [{ label: "Status", url: "https://example.com/status" }],
        });
    });

    it("keeps valid modules and defaults a missing credential to session", () => {
        const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
        const entry = validModule();
        delete entry["credential"];
        const config = parseUiConfig({ modules: [entry] });
        expect(config.modules).toEqual([
            {
                id: "example-module",
                route: "example",
                label: { "en-US": "Example", "pt-BR": "Exemplo" },
                icon: "grid",
                assets: "/_example-module/",
                api: "/v1/example-module/",
                credential: "session",
            },
        ]);
        expect(warn).not.toHaveBeenCalled();
    });

    it("treats a missing modules field as an empty list without warning", () => {
        const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
        expect(parseUiConfig({}).modules).toEqual([]);
        expect(warn).not.toHaveBeenCalled();
    });

    it("drops invalid module entries with a warning and keeps valid ones", () => {
        const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
        const entries: unknown[] = [
            validModule(),
            validModule({ route: "other", assets: "/_other/", api: "/v1/other/" }),
            validModule({
                id: "other-module",
                assets: "/_other-module/",
                api: "/v1/other-module/",
            }),
            validModule({
                id: "reserved-module",
                route: "inbox",
                assets: "/_reserved-module/",
                api: "/v1/reserved-module/",
            }),
            validModule({
                id: "flows-module",
                route: "flows",
                assets: "/_flows-module/",
                api: "/v1/flows-module/",
            }),
            validModule({
                id: "label-module",
                route: "labelled",
                label: { "pt-BR": "Exemplo" },
                assets: "/_label-module/",
                api: "/v1/label-module/",
            }),
            validModule({
                id: "Bad Id",
                route: "plain",
                assets: "/_plain/",
                api: "/v1/plain/",
            }),
            validModule({
                id: "icon-module",
                route: "iconed",
                icon: "rocket",
                assets: "/_icon-module/",
                api: "/v1/icon-module/",
            }),
            validModule({
                id: "prefix-module",
                route: "prefixed",
                assets: "/_prefix-module/",
                api: "/v1/orgs/",
            }),
            validModule({
                id: "asset-module",
                route: "assets",
                assets: "/v1/asset-module/",
                api: "/v1/asset-module/",
            }),
            validModule({
                id: "credential-module",
                route: "credentialed",
                credential: "token",
                assets: "/_credential-module/",
                api: "/v1/credential-module/",
            }),
            validModule({
                id: "overlap-module",
                route: "overlapping",
                assets: "/_example-module/",
                api: "/v1/overlap-module/",
            }),
            validModule({
                id: "section-module",
                route: "sectioned",
                section: "top",
                assets: "/_section-module/",
                api: "/v1/section-module/",
            }),
            validModule({
                id: "managed-module",
                route: "managed",
                section: "management",
                assets: "/_managed-module/",
                api: "/v1/managed-module/",
            }),
            "not a module",
        ];

        const config = parseUiConfig({ modules: entries });

        expect(config.modules).toEqual([
            {
                id: "example-module",
                route: "example",
                label: { "en-US": "Example", "pt-BR": "Exemplo" },
                icon: "grid",
                assets: "/_example-module/",
                api: "/v1/example-module/",
                credential: "session",
            },
            {
                id: "managed-module",
                route: "managed",
                label: { "en-US": "Example", "pt-BR": "Exemplo" },
                icon: "grid",
                assets: "/_managed-module/",
                api: "/v1/managed-module/",
                credential: "session",
                section: "management",
            },
        ]);
        expect(warn).toHaveBeenCalledTimes(entries.length - 2);
        const messages = warn.mock.calls.map((call) => String(call[0]));
        expect(messages.some((message) => message.includes("duplicate id"))).toBe(true);
        expect(messages.some((message) => message.includes("duplicate route"))).toBe(true);
        expect(messages.some((message) => message.includes("built-in Console segment"))).toBe(true);
        expect(messages.some((message) => message.includes("en-US"))).toBe(true);
        expect(messages.some((message) => message.includes("slug"))).toBe(true);
        expect(messages.some((message) => message.includes("icon"))).toBe(true);
        expect(messages.some((message) => message.includes("overlaps a Harness-owned prefix"))).toBe(true);
        expect(messages.some((message) => message.includes("/_<slug>/"))).toBe(true);
        expect(messages.some((message) => message.includes("credential"))).toBe(true);
        expect(messages.some((message) => message.includes("section"))).toBe(true);
        expect(messages.some((message) => message.includes("overlaps another module"))).toBe(true);
        expect(messages.some((message) => message.includes("not an object"))).toBe(true);
    });

    it("warns and returns an empty list for a modules value that is not an array", () => {
        const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
        expect(parseUiConfig({ modules: "example" }).modules).toEqual([]);
        expect(warn).toHaveBeenCalledTimes(1);
        expect(String(warn.mock.calls[0]?.[0])).toContain("expected an array");
    });
});

describe("loadUiConfig", () => {
    it("requests the route with Accept JSON and parses the body", async () => {
        const fetcher = vi.fn(
            async (_input: RequestInfo | URL, _init?: RequestInit) => ({
                ok: true,
                json: async () => FULL,
            }),
        );

        const config = await loadUiConfig(fetcher as unknown as typeof fetch);

        expect(config).toEqual(FULL);
        expect(fetcher).toHaveBeenCalledTimes(1);
        const call = fetcher.mock.calls[0];
        expect(call?.[0]).toBe("/admin/v1/ui-config");
        expect(call?.[1]).toMatchObject({
            method: "GET",
            headers: { Accept: "application/json" },
        });
    });

    it("returns the defaults on a non-2xx answer", async () => {
        const fetcher = vi.fn(async () => new Response("", { status: 404 }));

        const config = await loadUiConfig(fetcher as unknown as typeof fetch);

        expect(config).toEqual(DEFAULT_UI_CONFIG);
    });

    it("returns the defaults when the network rejects", async () => {
        const fetcher = vi.fn(async () => {
            throw new TypeError("Failed to fetch");
        });

        const config = await loadUiConfig(fetcher as unknown as typeof fetch);

        expect(config).toEqual(DEFAULT_UI_CONFIG);
    });

    it("returns the defaults on a malformed body", async () => {
        const fetcher = vi.fn(async () => new Response("not json", { status: 200 }));

        const config = await loadUiConfig(fetcher as unknown as typeof fetch);

        expect(config).toEqual(DEFAULT_UI_CONFIG);
    });

    it("aborts after three seconds and returns the defaults", async () => {
        vi.useFakeTimers();
        let signal: AbortSignal | undefined;
        const fetcher = vi.fn(
            (_input: RequestInfo | URL, init?: RequestInit) =>
                new Promise<Response>(() => {
                    signal = init?.signal ?? undefined;
                }),
        );

        const pending = loadUiConfig(fetcher as unknown as typeof fetch);
        await vi.advanceTimersByTimeAsync(3000);

        const config = await pending;
        expect(config).toEqual(DEFAULT_UI_CONFIG);
        expect(signal?.aborted).toBe(true);
        expect(fetcher).toHaveBeenCalledTimes(1);
    });
});
