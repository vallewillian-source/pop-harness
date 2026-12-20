import { describe, expect, it } from "vitest";
import { PRODUCT_PROFILE_SCHEMA, isHttpOrigin, validateProductProfile, type ProductProfile } from "./product";

const promptProfile: ProductProfile = {
    schema: 1,
    id: "pop-harness",
    appId: "io.github.vallewillian-source.popharness",
    productName: "POP Harness",
    executableName: "pop-harness",
    description: "POP Harness Console desktop app",
    linuxCategory: "Network",
    server: { mode: "prompt" },
};

function base(overrides: Record<string, unknown>): Record<string, unknown> {
    return { ...promptProfile, ...overrides };
}

function errorCodes(input: unknown): string[] {
    const result = validateProductProfile(input);
    return result.ok ? [] : result.errors.map((error) => error.code);
}

function errorFields(input: unknown): string[] {
    const result = validateProductProfile(input);
    return result.ok ? [] : result.errors.map((error) => error.field);
}

describe("validateProductProfile", () => {
    it("accepts a prompt-mode product profile", () => {
        const result = validateProductProfile(promptProfile);
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.profile).toEqual(promptProfile);
        }
    });

    it.each([true, false])("accepts a prompt server with local=%p", (local) => {
        expect(errorCodes(base({ server: { mode: "prompt", local } }))).toEqual([]);
    });

    it("rejects a fixed server with local", () => {
        expect(errorCodes(base({ server: { mode: "fixed", url: "http://127.0.0.1:18491", local: true } }))).toEqual([
            "unknown_server_key",
        ]);
        expect(errorFields(base({ server: { mode: "fixed", url: "http://127.0.0.1:18491", local: true } }))).toEqual([
            "server.local",
        ]);
    });

    it.each(["true", 1, null, {}])("rejects a non-boolean server.local %p", (local) => {
        expect(errorCodes(base({ server: { mode: "prompt", local } }))).toEqual(["invalid_server_local"]);
    });

    it("accepts a fixed-mode product profile with a canonical origin", () => {
        const input = base({ server: { mode: "fixed", url: "http://127.0.0.1:18491" } });
        const result = validateProductProfile(input);
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.profile.server).toEqual({ mode: "fixed", url: "http://127.0.0.1:18491" });
        }
    });

    it("accepts a fixed-mode url that is a canonical origin", () => {
        expect(errorCodes(base({ server: { mode: "fixed", url: "https://example.com" } }))).toEqual([]);
    });

    it("accepts the schema constant", () => {
        expect(PRODUCT_PROFILE_SCHEMA).toBe(1);
    });

    it.each([null, undefined, [], "profile", 42, true])("rejects a non-object input: %p", (input) => {
        expect(errorCodes(input)).toEqual(["not_object"]);
    });

    it("rejects an unknown top-level key", () => {
        expect(errorCodes(base({ extra: "value" }))).toEqual(["unknown_key"]);
        expect(errorFields(base({ extra: "value" }))).toEqual(["extra"]);
    });

    it.each(["schema", "id", "appId", "productName", "executableName", "description", "linuxCategory", "server"])(
        "rejects a missing %s key",
        (key) => {
            const input = { ...promptProfile } as Record<string, unknown>;
            delete input[key];
            expect(errorCodes(input)).toContain("missing_key");
            expect(errorFields(input)).toContain(key);
        },
    );

    it.each([0, 2, "1", null])("rejects schema %p", (schema) => {
        expect(errorCodes(base({ schema }))).toEqual(["invalid_schema"]);
    });

    it.each(["pop-harness", "pop", "console-2", "a1-b2-c3"])("accepts id %s", (id) => {
        expect(errorCodes(base({ id }))).toEqual([]);
    });

    it.each(["", "POP-Harness", "pop_harness", "-pop", "pop-", "pop--harness", "pop harness", "pop.harness", 12])(
        "rejects id %p",
        (id) => {
            expect(errorCodes(base({ id }))).toEqual(["invalid_id"]);
        },
    );

    it.each([
        "io.github.vallewillian-source.popharness",
        "com.example.console",
        "org.example-team.app",
        "Com.Example.App",
    ])("accepts appId %s", (appId) => {
        expect(errorCodes(base({ appId }))).toEqual([]);
    });

    it.each([
        "",
        "single",
        ".leading",
        "trailing.",
        "double..dot",
        "com.-bad.app",
        "com.bad-.app",
        "com.bad label.app",
        "com.1bad.app",
        42,
    ])("rejects appId %p", (appId) => {
        expect(errorCodes(base({ appId }))).toEqual(["invalid_app_id"]);
    });

    it.each(["", "   ", 12, null])("rejects productName %p", (productName) => {
        expect(errorCodes(base({ productName }))).toEqual(["invalid_product_name"]);
    });

    it.each(["pop-harness", "app", "desktop-2", "web-1"])("accepts executableName %s", (executableName) => {
        expect(errorCodes(base({ executableName }))).toEqual([]);
    });

    it.each(["", "Pop-Harness", "pop_harness", "pop harness", "pop.harness", "pop/harness", 7])(
        "rejects executableName %p",
        (executableName) => {
            expect(errorCodes(base({ executableName }))).toEqual(["invalid_executable_name"]);
        },
    );

    it.each(["", "A description", 12, null, []])("checks description %p is a string", (description) => {
        const codes = errorCodes(base({ description }));
        if (typeof description === "string") {
            expect(codes).toEqual([]);
        } else {
            expect(codes).toEqual(["invalid_description"]);
        }
    });

    it.each(["Network", "Office", "Utility", ""])("accepts linuxCategory %p", (linuxCategory) => {
        expect(errorCodes(base({ linuxCategory }))).toEqual([]);
    });

    it.each([12, null, [], {}])("rejects linuxCategory %p", (linuxCategory) => {
        expect(errorCodes(base({ linuxCategory }))).toEqual(["invalid_linux_category"]);
    });

    it.each([null, "prompt", [], 5])("rejects a non-object server %p", (server) => {
        expect(errorCodes(base({ server }))).toEqual(["invalid_server"]);
    });

    it.each([undefined, "", "auto", "PROMPT", 1])("rejects server mode %p", (mode) => {
        expect(errorCodes(base({ server: { mode } }))).toEqual(["invalid_server_mode"]);
    });

    it("rejects extra keys in a prompt server", () => {
        expect(errorCodes(base({ server: { mode: "prompt", url: "http://127.0.0.1:18491" } }))).toEqual([
            "unknown_server_key",
        ]);
    });

    it("rejects extra keys in a fixed server", () => {
        expect(errorCodes(base({ server: { mode: "fixed", url: "http://127.0.0.1:18491", extra: true } }))).toEqual([
            "unknown_server_key",
        ]);
    });

    it("rejects a fixed server without a url", () => {
        expect(errorCodes(base({ server: { mode: "fixed" } }))).toEqual(["missing_server_url"]);
    });

    it.each([
        "",
        "not-a-url",
        "example.com",
        "ftp://example.com",
        "ws://example.com",
        "https://example.com/",
        "http://127.0.0.1:18491/",
        "http://example.com/path",
        "http://example.com//",
        "http://example.com/?query=1",
        "http://example.com?query=1",
        "http://example.com/#fragment",
        "http://example.com#fragment",
        "http://user:pass@example.com",
        " http://example.com",
        "http://example.com ",
        "http://example.com/./",
    ])("rejects fixed server url %p", (url) => {
        expect(errorCodes(base({ server: { mode: "fixed", url } }))).toEqual(["invalid_server_url"]);
    });

    it("collects errors from several fields", () => {
        const codes = errorCodes(base({ schema: 2, id: "Bad", unknownField: true }));
        expect(codes).toContain("unknown_key");
        expect(codes).toContain("invalid_schema");
        expect(codes).toContain("invalid_id");
    });
});

describe("isHttpOrigin", () => {
    it.each([
        "http://127.0.0.1:18491",
        "http://localhost:8080",
        "https://example.com",
        "http://[::1]:18491",
    ])("accepts %s", (value) => {
        expect(isHttpOrigin(value)).toBe(true);
    });

    it.each([
        "",
        "https://example.com/",
        "example.com",
        "ftp://example.com",
        "http://example.com/path",
        "http://example.com/?query=1",
        "http://example.com/#fragment",
        "http://user:pass@example.com",
        "http://example.com:80",
        " https://example.com",
    ])("rejects %s", (value) => {
        expect(isHttpOrigin(value)).toBe(false);
    });
});
