import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import en from "../i18n/en-US/catalogue.json";
import pt from "../i18n/pt-BR/catalogue.json";
import { createTranslator, resolveLocale } from "./i18n";

const enRecord: Record<string, string> = en;
const ptRecord: Record<string, string> = pt;

function placeholders(value: string): string[] {
    return [...value.matchAll(/\{([A-Za-z0-9_]+)\}/g)].map((match) => match[1] ?? "").sort();
}

describe("i18n catalogues", () => {
    it("have identical key sets", () => {
        expect(Object.keys(enRecord).sort()).toEqual(Object.keys(ptRecord).sort());
    });

    it("have non-empty values with matching placeholders", () => {
        for (const key of Object.keys(enRecord)) {
            const english = enRecord[key] ?? "";
            const portuguese = ptRecord[key] ?? "";
            expect(english.trim().length, key).toBeGreaterThan(0);
            expect(portuguese.trim().length, key).toBeGreaterThan(0);
            expect(placeholders(portuguese), key).toEqual(placeholders(english));
        }
    });

    it("translates, interpolates and resolves locales", () => {
        const english = createTranslator("en-US");
        const portuguese = createTranslator("pt-BR");
        const titleKey = "connect.title" as const;
        expect(english(titleKey, { product: "Acme" })).toBe((enRecord[titleKey] ?? "").replace("{product}", "Acme"));
        expect(english("connect.error.empty")).toBe(enRecord["connect.error.empty"]);
        expect(portuguese("connect.error.empty")).toBe(ptRecord["connect.error.empty"]);
        const retryKey = "offline.retryIn" as const;
        expect(portuguese(retryKey, { seconds: 4 })).toBe((ptRecord[retryKey] ?? "").replace("{seconds}", "4"));
        expect(resolveLocale("pt-BR")).toBe("pt-BR");
        expect(resolveLocale("en-US")).toBe("en-US");
        expect(resolveLocale("fr-FR")).toBe("en-US");
        expect(resolveLocale(undefined)).toBe("en-US");
        expect(portuguese("probe.error.not_harness", { product: "Acme" })).toContain("Acme");
        expect(english("connect.insecureHttpWarning", { unused: "x" })).toBe(enRecord["connect.insecureHttpWarning"]);
    });
});

describe("renderer source uses the catalogues", () => {
    const dir = resolve(process.cwd(), "src/renderer");

    function collect(directory: string, prefix: string): Array<{ name: string; path: string }> {
        const entries: Array<{ name: string; path: string }> = [];
        for (const entry of readdirSync(directory, { withFileTypes: true })) {
            const relative = prefix === "" ? entry.name : `${prefix}/${entry.name}`;
            const full = resolve(directory, entry.name);
            if (entry.isDirectory()) {
                entries.push(...collect(full, relative));
                continue;
            }
            if (/\.(ts|tsx)$/.test(entry.name) && !/\.test\./.test(entry.name)) {
                entries.push({ name: relative, path: full });
            }
        }
        return entries;
    }

    const files = collect(dir, "");

    it("covers every renderer source file", () => {
        expect(files.some((file) => file.name === "setup.tsx")).toBe(true);
        expect(files.some((file) => file.name.startsWith("setup/"))).toBe(true);
    });

    it("only passes existing catalogue keys to the translator", () => {
        const keys = new Set(Object.keys(enRecord));
        for (const file of files) {
            const content = readFileSync(file.path, "utf8");
            for (const match of content.matchAll(/\bt\("([^"]+)"/g)) {
                const key = match[1] ?? "";
                expect(keys.has(key), `${file.name}: ${key}`).toBe(true);
            }
        }
    });

    it("has no literal user-facing JSX text or text attributes", () => {
        for (const file of files) {
            if (!file.name.endsWith(".tsx")) {
                continue;
            }
            const content = readFileSync(file.path, "utf8");
            const textNodes = [...content.matchAll(/>\s*[A-Za-z][^<>{}=;()]*</g)].map((match) => match[0]);
            expect(textNodes, file.name).toEqual([]);
            const literalAttributes = [...content.matchAll(/\b(?:aria-label|title|placeholder|alt)="[^"]*[A-Za-z][^"]*"/g)].map(
                (match) => match[0],
            );
            expect(literalAttributes, file.name).toEqual([]);
        }
    });
});
