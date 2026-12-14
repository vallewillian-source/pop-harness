import type { Agent } from "../../../api/agents";
import type { Org } from "../../../api/client";
import {
    defaultStructured,
    type Instructions,
    type Structured,
} from "../../../api/instructions";
import { flatCatalogs } from "../../../i18n/catalog";
import { PROMPT_TEXT, promptTextOf } from "../../../i18n/prompt";

export type SpeechMode = "guided" | "free";

export function baseStructured(
    instructions: Instructions | null,
    agent: Agent | null,
    org: Org | null,
): Structured {
    const base = instructions ? instructions.structured : defaultStructured();
    if (instructions === null) {
        if (base.identity.name.trim() === "") base.identity.name = agent?.name ?? "";
        if (base.identity.role.trim() === "") base.identity.role = agent?.description ?? "";
        if (base.identity.company.trim() === "") base.identity.company = org?.name ?? "";
    }
    return base;
}

export function initialMode(instructions: Instructions | null): SpeechMode {
    if (instructions === null) return "guided";
    if (instructions.derived_from_json) return "guided";
    return instructions.markdown.trim() === "" ? "guided" : "free";
}

export function isFreeSource(instructions: Instructions | null): boolean {
    if (instructions === null) return false;
    return !instructions.derived_from_json && instructions.markdown.trim() !== "";
}

function fold(text: string): string {
    return text
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase()
        .trim();
}

function bulletize(text: string): string {
    return text
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line !== "")
        .map((line) => (line.startsWith("- ") ? line : `- ${line}`))
        .join("\n");
}

export function composeMarkdown(
    value: Structured,
    agentName: string,
    orgName: string,
): string {
    const name = value.identity.name.trim() === "" ? agentName : value.identity.name.trim();
    const company =
        value.identity.company.trim() === "" ? orgName : value.identity.company.trim();
    const promptText = promptTextOf(value.tone.language);
    const parts: string[] = [company === "" ? `# ${name}` : `# ${name} — ${company}`];
    if (value.identity.company_description.trim() !== "") {
        parts.push(value.identity.company_description.trim());
    }
    if (value.scope.does.trim() !== "") {
        parts.push(`## ${promptText.doesHeading}`, bulletize(value.scope.does));
    }
    if (value.scope.does_not.trim() !== "") {
        parts.push(`## ${promptText.doesNotHeading}`, bulletize(value.scope.does_not));
    }
    if (value.extra_instructions.trim() !== "") {
        parts.push(value.extra_instructions.trim());
    }
    return parts.join("\n\n");
}

type Section = "intro" | "does" | "doesNot" | "extra";

function plainLabel(value: string): string {
    return fold(value.replace(/\*\*/g, "").replace(/^#+\s*/, "").replace(/:\s*$/, ""));
}

const PROMPT_HEADINGS = Object.values(PROMPT_TEXT).map((text) => ({
    does: fold(text.doesHeading),
    doesNot: fold(text.doesNotHeading),
    scope: plainLabel(text.scopeHeading),
    scopeDoes: plainLabel(text.scopeDoesLabel),
    scopeDoesNot: plainLabel(text.scopeDoesNotLabel),
}));

const CATALOG_HEADINGS = (["en-US", "pt-BR"] as const).map((locale) => ({
    does: fold(flatCatalogs[locale]["agentSpeech.doesLabel"]),
    doesNot: fold(flatCatalogs[locale]["agentSpeech.doesNotLabel"]),
}));

function scopeSection(key: string): Section | null {
    if (
        PROMPT_HEADINGS.some(
            (entry) => key.includes(entry.doesNot) || key.includes(entry.scopeDoesNot),
        ) ||
        CATALOG_HEADINGS.some((entry) => key.includes(entry.doesNot)) ||
        key.includes("does not")
    ) {
        return "doesNot";
    }
    if (
        PROMPT_HEADINGS.some(
            (entry) =>
                key.includes(entry.does) ||
                key.includes(entry.scope) ||
                key.includes(entry.scopeDoes),
        ) ||
        CATALOG_HEADINGS.some((entry) => key.includes(entry.does)) ||
        key.includes("scope")
    ) {
        return "does";
    }
    return null;
}

function scopeLabelSection(label: string): Section | null {
    if (PROMPT_HEADINGS.some((entry) => entry.scopeDoesNot === label)) return "doesNot";
    if (PROMPT_HEADINGS.some((entry) => entry.scopeDoes === label)) return "does";
    return null;
}


export function structuredFromMarkdown(
    markdown: string,
    current: Structured,
): { value: Structured; found: boolean } {
    const next: Structured = {
        ...current,
        identity: { ...current.identity },
        scope: { ...current.scope, handoff: { ...current.scope.handoff } },
    };
    let name = "";
    let company = "";
    let intro: string[] = [];
    const does: string[] = [];
    const doesNot: string[] = [];
    const extra: string[] = [];
    let section: Section = "intro";
    let found = false;

    for (const raw of markdown.split(/\r?\n/)) {
        const line = raw.trimEnd();
        const heading = /^(#{1,6})\s+(.*)$/.exec(line);
        if (heading !== null) {
            const level = heading[1]?.length ?? 1;
            const text = heading[2]?.trim() ?? "";
            if (level === 1 && name === "") {
                const parts = text.split(/\s+[—–-]\s+/);
                name = parts[0]?.trim() ?? "";
                company = parts.slice(1).join(" - ").trim();
                if (name !== "") found = true;
                section = "intro";
                continue;
            }
            const key = fold(text);
            const scope = scopeSection(key);
            if (scope === "doesNot") {
                section = "doesNot";
                found = true;
            } else if (scope === "does") {
                section = "does";
                found = true;
            } else {
                section = "extra";
            }
            continue;
        }
        if (line.trim() === "") continue;
        const labelled = /^\*\*(.+?):\*\*\s*(.*)$/.exec(line.trim());
        if (labelled !== null) {
            const labelledSection = scopeLabelSection(fold(labelled[1]?.trim() ?? ""));
            if (labelledSection === "doesNot") {
                section = "doesNot";
                found = true;
                const item = labelled[2]?.trim() ?? "";
                if (item !== "") doesNot.push(item);
                continue;
            }
            if (labelledSection === "does") {
                section = "does";
                found = true;
                const item = labelled[2]?.trim() ?? "";
                if (item !== "") does.push(item);
                continue;
            }
        }
        const bullet = /^\s*(?:[-*]|\d+[.)])\s+(.*)$/.exec(line);
        if (bullet !== null) {
            const item = bullet[1]?.trim() ?? "";
            if (item === "") continue;
            if (section === "does") does.push(item);
            else if (section === "doesNot") doesNot.push(item);
            else if (section === "extra") extra.push(item);
            continue;
        }
        if (section === "does") does.push(line.trim());
        else if (section === "doesNot") doesNot.push(line.trim());
        else if (section === "extra") extra.push(line.trim());
        else intro.push(line.trim());
    }

    if (name !== "") next.identity.name = name;
    if (company !== "") next.identity.company = company;
    if (intro.length > 0) next.identity.company_description = intro.join(" ");
    if (does.length > 0) next.scope.does = does.join(" ");
    if (doesNot.length > 0) next.scope.does_not = doesNot.join(" ");
    if (extra.length > 0) {
        const merged = [next.extra_instructions.trim(), extra.join(" ")]
            .filter((item) => item !== "")
            .join("\n");
        next.extra_instructions = merged;
    }
    return { value: next, found };
}
