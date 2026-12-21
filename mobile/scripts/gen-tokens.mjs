import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const mobileRoot = join(here, "..");
const sourcePath = join(mobileRoot, "..", "console", "src", "styles", "tokens.css");
const outputPath = join(mobileRoot, "src", "theme", "tokens.ts");

const fallbackDark = {
    "--pop-spacing-xl": "16px",
    "--pop-spacing-2xl": "22px",
    "--pop-font-size-display-sm": "24px",
    "--pop-identity-analytics": "#14b8a6",
    "--pop-identity-agents": "#3b82f6",
    "--pop-identity-members": "#a855f7",
    "--pop-identity-clients": "#06b6d4",
    "--pop-accent-hover": "#f6af39",
    "--pop-accent-pressed": "#d8921f",
    "--pop-accent-deep": "#f5a623",
    "--pop-accent-line": "rgb(245 166 35 / 0.35)",
    "--pop-success-soft": "#21332c",
    "--pop-success-line": "#2e4f40",
    "--pop-danger-soft": "#2f1f20",
    "--pop-danger-line": "#492628",
    "--pop-danger-fill": "#c24a4a",
    "--pop-danger-fill-hover": "#d45757",
    "--pop-warn-line": "#58421c",
    "--pop-neutral-fill": "#2a2f34",
    "--pop-neutral-fill-hover": "#35393e",
    "--pop-neutral-fill-pressed": "#272c31",
};

const fallbackLight = {
    "--pop-identity-analytics": "#0d9488",
};

const aliasDark = {
    "--pop-bg": "--poph-bg",
    "--pop-surface-panel": "--poph-bg",
    "--pop-surface-card": "--poph-surface-raised",
    "--pop-surface-card-tile": "--poph-bg",
    "--pop-surface-card-control": "--poph-bg",
    "--pop-surface-panel-field": "--poph-surface-raised",
    "--pop-surface-panel-active": "--poph-surface-raised",
    "--pop-surface-panel-chip": "--poph-bg",
    "--pop-text-muted-card": "--poph-text-muted",
    "--pop-success-text-card": "--poph-success",
    "--pop-surface": "--poph-surface",
    "--pop-surface-raised": "--poph-surface-raised",
    "--pop-surface-glass": "--poph-surface-raised",
    "--pop-surface-hover": "--poph-surface-hover",
    "--pop-shell": "--poph-bg",
    "--pop-container": "--poph-surface-raised",
    "--pop-hover": "--poph-surface-hover",
    "--pop-line": "--poph-line",
    "--pop-line-strong": "--poph-line-strong",
    "--pop-text-primary": "--poph-text-primary",
    "--pop-text-secondary": "--poph-text-secondary",
    "--pop-text-muted": "--poph-text-muted",
    "--pop-accent": "--poph-accent",
    "--pop-accent-text": "--poph-accent-text",
    "--pop-success": "--poph-success",
    "--pop-danger": "--poph-danger",
    "--pop-warn-soft": "--pop-accent-soft",
};

function parseBlock(css, selector) {
    const start = css.indexOf(selector);
    if (start < 0) throw new Error(`selector not found: ${selector}`);
    const open = css.indexOf("{", start);
    let depth = 0;
    let end = open;
    for (let i = open; i < css.length; i++) {
        if (css[i] === "{") depth++;
        if (css[i] === "}") {
            depth--;
            if (depth === 0) {
                end = i;
                break;
            }
        }
    }
    const body = css.slice(open + 1, end);
    const vars = new Map();
    for (const match of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
        vars.set(match[1], match[2].trim());
    }
    return vars;
}

function resolveVars(vars, fallback) {
    const resolved = new Map();
    const resolveValue = (value, seen) =>
        value.replace(/var\((--[\w-]+)\)/g, (whole, name) => {
            if (seen.has(name)) return whole;
            const next = vars.get(name) ?? fallback[name];
            if (next === undefined) return whole;
            return resolveValue(next, new Set([...seen, name]));
        });
    for (const [name, value] of vars) {
        resolved.set(name, resolveValue(value, new Set([name])));
    }
    return resolved;
}

function camel(name) {
    return name
        .replace(/^--/, "")
        .replace(/-([a-z0-9])/g, (_, ch) => ch.toUpperCase());
}

function buildTokens() {
    const css = readFileSync(sourcePath, "utf8");
    const rootVars = parseBlock(css, ":root");
    const lightVars = parseBlock(css, '[data-theme="light"]');

    const darkMerged = new Map(rootVars);
    for (const name of lightVars.keys()) {
        if (!darkMerged.has(name) && aliasDark[name]) {
            darkMerged.set(name, `var(${aliasDark[name]})`);
        } else if (!darkMerged.has(name) && fallbackDark[name]) {
            darkMerged.set(name, fallbackDark[name]);
        }
    }
    const dark = resolveVars(darkMerged, fallbackDark);

    const lightMerged = new Map(darkMerged);
    for (const [name, value] of lightVars) lightMerged.set(name, value);
    const light = resolveVars(lightMerged, { ...fallbackDark, ...fallbackLight });

    const names = [...new Set([...dark.keys(), ...light.keys()])].sort();
    const render = (map) =>
        names
            .map((name) => `    ${camel(name)}: ${JSON.stringify(map.get(name) ?? map.get(name) ?? "")},`)
            .join("\n");

    return [
        "export const darkTokens = {",
        render(dark),
        "} as const;",
        "",
        "export const lightTokens = {",
        render(light),
        "} as const;",
        "",
        "export type ThemeMode = \"dark\" | \"light\";",
        "",
        "export type ThemeTokens = typeof darkTokens;",
        "",
        "export const tokensByMode: Record<ThemeMode, ThemeTokens> = {",
        "    dark: darkTokens,",
        "    light: lightTokens as unknown as ThemeTokens,",
        "};",
        "",
    ].join("\n");
}

if (process.argv.includes("--stdout")) {
    process.stdout.write(buildTokens());
} else {
    writeFileSync(outputPath, buildTokens());
}
