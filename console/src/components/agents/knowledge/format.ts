import type { I18n } from "../../../i18n/types";

const MINUTE = 60;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const WEEK = 7 * DAY;
const MONTH = 30 * DAY;
const YEAR = 365 * DAY;

type Translator = I18n["translate"];

function secondsOf(value: number): number {
    return value > 1e12 ? Math.round(value / 1000) : value;
}

export function relativeTime(at: number, t: Translator, now: number = Date.now()): string {
    const delta = Math.max(0, Math.floor(now / 1000) - secondsOf(at));
    if (delta < MINUTE) return t("agentKnowledgeTab.timeNow");
    if (delta < HOUR) {
        return t("agentKnowledgeTab.timeMinutes", { count: Math.floor(delta / MINUTE) });
    }
    if (delta < DAY) {
        return t("agentKnowledgeTab.timeHours", { count: Math.floor(delta / HOUR) });
    }
    if (delta < WEEK) {
        return t("agentKnowledgeTab.timeDays", { count: Math.floor(delta / DAY) });
    }
    if (delta < MONTH) {
        return t("agentKnowledgeTab.timeWeeks", { count: Math.floor(delta / WEEK) });
    }
    if (delta < YEAR) {
        const months = Math.floor(delta / MONTH);
        return t(
            months === 1
                ? "agentKnowledgeTab.timeMonthsOne"
                : "agentKnowledgeTab.timeMonthsMany",
            { count: months },
        );
    }
    const years = Math.floor(delta / YEAR);
    return t(
        years === 1 ? "agentKnowledgeTab.timeYearsOne" : "agentKnowledgeTab.timeYearsMany",
        { count: years },
    );
}

export function snippetCountLabel(count: number, t: Translator): string {
    return t(
        count === 1 ? "agentKnowledgeTab.groupSnippetsOne" : "agentKnowledgeTab.groupSnippetsMany",
        { count },
    );
}

export function groupUsageLabel(
    group: { agents?: string[] },
    agentId: string,
    agentName: string,
    t: Translator,
): string {
    const count = group.agents?.length ?? 0;
    if (count <= 1) return t("agentKnowledgeTab.groupUsageOnly", { name: agentName });
    if (group.agents?.every((id) => id === agentId) ?? false) {
        return t("agentKnowledgeTab.groupUsageOnly", { name: agentName });
    }
    return t(
        count === 1
            ? "agentKnowledgeTab.groupUsageOne"
            : "agentKnowledgeTab.groupUsageMany",
        { count },
    );
}

export function splitText(content: string, limit: number): string[] {
    const normalized = content.replace(/\r\n/g, "\n").trim();
    if (normalized === "") return [];

    const chunks: string[] = [];
    let buffer = "";

    const flush = () => {
        const value = buffer.trim();
        if (value !== "") chunks.push(value);
        buffer = "";
    };

    for (const paragraph of normalized.split(/\n{2,}/)) {
        for (const block of breakParagraph(paragraph, limit)) {
            if (buffer === "") {
                buffer = block;
                continue;
            }
            if (buffer.length + 2 + block.length <= limit) {
                buffer = `${buffer}\n\n${block}`;
                continue;
            }
            flush();
            buffer = block;
        }
    }
    flush();
    return chunks;
}

function breakParagraph(paragraph: string, limit: number): string[] {
    const trimmed = paragraph.trim();
    if (trimmed === "") return [];
    if (trimmed.length <= limit) return [trimmed];

    const parts: string[] = [];
    let current = "";
    for (const line of trimmed.split("\n")) {
        const candidate = current === "" ? line : `${current}\n${line}`;
        if (candidate.length <= limit) {
            current = candidate;
            continue;
        }
        if (current !== "") parts.push(current);
        current = line;
    }
    if (current !== "") parts.push(current);

    const output: string[] = [];
    for (const part of parts) {
        if (part.length <= limit) {
            output.push(part);
            continue;
        }
        let rest = part;
        while (rest.length > limit) {
            const cut = rest.lastIndexOf(" ", limit);
            const end = cut > limit / 2 ? cut : limit;
            output.push(rest.slice(0, end).trim());
            rest = rest.slice(end).trim();
        }
        if (rest !== "") output.push(rest);
    }
    return output;
}

export function snippetTitle(chunk: string, fileBase: string, part: number, t: Translator): string {
    const firstLine = chunk.split("\n").map((line) => line.trim()).find((line) => line !== "");
    if (firstLine !== undefined && firstLine.length > 0 && firstLine.length <= 120) {
        return firstLine;
    }
    const label = t("agentKnowledgeTab.uploadPart", { count: part });
    return `${fileBase} · ${label}`;
}

export function fileBaseName(name: string): string {
    const dot = name.lastIndexOf(".");
    const base = dot > 0 ? name.slice(0, dot) : name;
    return base.trim() === "" ? name : base.trim();
}

export function sizeLabel(bytes: number, format: (value: number, options?: Intl.NumberFormatOptions) => string): string {
    if (bytes < 1024 * 1024) {
        return `${format(Math.max(1, Math.round(bytes / 1024)))} KB`;
    }
    return `${format(bytes / (1024 * 1024), {
        minimumFractionDigits: 1,
        maximumFractionDigits: 1,
    })} MB`;
}
