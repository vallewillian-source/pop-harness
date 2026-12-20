import { describe, expect, it } from "vitest";
import { renderPophToml, tomlString } from "./config-file.js";

describe("tomlString", () => {
    it("wraps a plain value in quotes", () => {
        expect(tomlString("abc")).toBe('"abc"');
    });

    it("escapes quotes, backslashes and control characters", () => {
        expect(tomlString('a"b')).toBe('"a\\"b"');
        expect(tomlString("a\\b")).toBe('"a\\\\b"');
        expect(tomlString("a\nb")).toBe('"a\\nb"');
        expect(tomlString("a\tb")).toBe('"a\\tb"');
        expect(tomlString("a\rb")).toBe('"a\\rb"');
        expect(tomlString(`a${String.fromCharCode(1)}b`)).toBe('"a\\u0001b"');
        expect(tomlString(`a${String.fromCharCode(0x7f)}b`)).toBe('"a\\u007fb"');
    });

    it("escapes a Windows path", () => {
        expect(tomlString("C:\\Users\\user\\POP Harness\\server")).toBe(
            '"C:\\\\Users\\\\user\\\\POP Harness\\\\server"',
        );
    });

    it("round-trips through JSON parsing", () => {
        const value = 'quote " backslash \\ newline \n tab \t unicode é';
        expect(JSON.parse(tomlString(value)) as string).toBe(value);
    });
});

describe("renderPophToml", () => {
    it("renders the documented sections with a provider and a token hash", () => {
        const rendered = renderPophToml({
            port: 7480,
            dataDirectory: "/home/user/.local/share/pop-harness/server/data",
            defaultLocale: "pt-BR",
            llm: { urlBase: "https://api.example.com/v1", model: "model-a" },
            globalTokenHash: "$argon2id$hash-value",
        });
        expect(rendered).toBe(
            [
                "[server]",
                'address = "127.0.0.1"',
                "port = 7480",
                "",
                "[data]",
                'directory = "/home/user/.local/share/pop-harness/server/data"',
                "",
                "[log]",
                'level = "info"',
                'format = "json"',
                "",
                "[llm]",
                'provider = "openai_compativel"',
                'url_base = "https://api.example.com/v1"',
                'key_env = "POPH_DESKTOP_LLM_KEY"',
                'model = "model-a"',
                "",
                "[auth]",
                'mode = "token"',
                "",
                "[ui]",
                'default_locale = "pt-BR"',
                "",
                "[media]",
                'backend = "disk"',
                "",
                "[admin]",
                "global_tokens = [",
                '  { label = "desktop", hash = "$argon2id$hash-value" },',
                "]",
                "",
            ].join("\n"),
        );
    });

    it("omits the llm and admin sections when not configured", () => {
        const rendered = renderPophToml({
            port: 7481,
            dataDirectory: "/srv/data",
            defaultLocale: "en-US",
            llm: null,
        });
        expect(rendered).not.toContain("[llm]");
        expect(rendered).not.toContain("[admin]");
        expect(rendered).toContain('format = "json"');
        expect(rendered).toContain('mode = "token"');
        expect(rendered.endsWith("\n")).toBe(true);
    });

    it("uses the key_env from the provider input", () => {
        const rendered = renderPophToml({
            port: 7480,
            dataDirectory: "/srv/data",
            defaultLocale: "en-US",
            llm: { urlBase: "http://127.0.0.1:9/v1", model: "smoke-model", keyEnv: "SMOKE_LLM_KEY" },
        });
        expect(rendered).toContain('key_env = "SMOKE_LLM_KEY"');
    });

    it("escapes values that carry quotes or backslashes", () => {
        const rendered = renderPophToml({
            port: 7480,
            dataDirectory: 'C:\\data\\"quoted"',
            defaultLocale: "en-US",
        });
        expect(rendered).toContain('directory = "C:\\\\data\\\\\\"quoted\\""');
    });

    it("honours an explicit address and token label", () => {
        const rendered = renderPophToml({
            address: "127.0.0.1",
            port: 7499,
            dataDirectory: "/srv/data",
            defaultLocale: "en-US",
            globalTokenHash: "hash",
            globalTokenLabel: "owner",
        });
        expect(rendered).toContain("port = 7499");
        expect(rendered).toContain('label = "owner"');
    });
});
