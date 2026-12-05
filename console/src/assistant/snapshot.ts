import type { Affordance, AffordanceRegistry } from "./registry";

export type AssistantLevel = "read" | "write" | "admin";

export type SnapshotScreen = {
    route: string;
    level: AssistantLevel;
    scope?: string;
};

const LEVEL_RANK: Record<AssistantLevel, number> = {
    read: 0,
    write: 1,
    admin: 2,
};

export const NAVIGATION: ReadonlyArray<{ route: string; level: AssistantLevel }> = [
    { route: "inbox", level: "read" },
    { route: "agents", level: "write" },
    { route: "knowledge", level: "write" },
    { route: "channels", level: "write" },
    { route: "team", level: "write" },
    { route: "products", level: "write" },
    { route: "company", level: "write" },
    { route: "help", level: "read" },
];

export function allowedRoutes(level: AssistantLevel): string[] {
    return NAVIGATION.filter((entry) => LEVEL_RANK[level] >= LEVEL_RANK[entry.level]).map(
        (entry) => entry.route,
    );
}

const TEXT_LIMIT = 60;
const ITEM_LIMIT = 40;
const ITEM_VISIBLE = 5;

function compact(value: string): string {
    return value.replace(/\s+/g, " ").trim();
}

function textValue(affordance: Affordance): string {
    if (affordance.value === undefined || affordance.value === null) return "";
    return String(affordance.value);
}

function isOn(affordance: Affordance): boolean {
    return affordance.value === true || affordance.value === "on" || affordance.value === "true";
}

function listLine(affordance: Affordance): string {
    const items = affordance.items ?? [];
    const total = affordance.total ?? items.length;
    const shown = items.slice(0, ITEM_VISIBLE).map((item) => compact(item).slice(0, ITEM_LIMIT));
    const remaining = Math.max(0, total - shown.length);
    let line = `l ${affordance.id} list ${total} "${compact(affordance.label)}":`;
    if (shown.length > 0) line += ` ${shown.join(", ")}`;
    if (remaining > 0) line += ` +${remaining} more`;
    return line;
}

function affordanceLine(affordance: Affordance): string {
    const id = affordance.id;
    const label = compact(affordance.label);
    switch (affordance.kind) {
        case "text": {
            const value = textValue(affordance);
            return `f ${id} text "${label}" ="${value.slice(0, TEXT_LIMIT)}" (${value.length}c)`;
        }
        case "number":
            return `f ${id} number "${label}" =${textValue(affordance)}`;
        case "select": {
            const options = (affordance.options ?? []).join("|");
            return `f ${id} select "${label}" =${textValue(affordance)} [${options}]`;
        }
        case "toggle":
            return `f ${id} toggle "${label}" =${isOn(affordance) ? "on" : "off"}`;
        case "tab":
            return `t ${id} tab "${label}"${affordance.active ? " [active]" : ""}`;
        case "button":
            return `b ${id} button "${label}"`;
        case "commit": {
            const commit = affordance.commit;
            const risk = commit?.risk ?? "R1";
            let line = `c ${id} commit "${label}" risk=${risk}`;
            if (affordance.dirty) line += " (dirty)";
            if (affordance.enabled === false) line += " (disabled)";
            if (commit?.destructive) line += " destructive";
            return line;
        }
        case "list":
            return listLine(affordance);
    }
}

function fullListLine(affordance: Affordance): string {
    const items = (affordance.items ?? []).map(compact);
    const total = affordance.total ?? items.length;
    let line = `l ${affordance.id} list ${total} "${compact(affordance.label)}":`;
    if (items.length > 0) line += ` ${items.join(", ")}`;
    return line;
}

export function readAffordanceFor(
    id: string,
    registry: AffordanceRegistry,
): string | undefined {
    const affordance = registry.get(id);
    if (affordance === undefined || affordance.visible === false) return undefined;
    switch (affordance.kind) {
        case "text": {
            const value = textValue(affordance);
            return `f ${id} text "${compact(affordance.label)}" ="${value}" (${value.length}c)`;
        }
        case "list":
            return fullListLine(affordance);
        default:
            return affordanceLine(affordance);
    }
}

export function snapshotFor(screen: SnapshotScreen, registry: AffordanceRegistry): string {
    const scope = screen.scope ? ` scope="${compact(screen.scope)}"` : "";
    const lines = [`@screen ${screen.route}${scope} (lvl ${screen.level})`];
    for (const affordance of registry.all()) {
        if (affordance.visible === false) continue;
        // A commit stays in the portrait when it cannot run yet, so the model
        // learns the action exists; its line carries `(disabled)`.
        if (affordance.kind !== "commit" && affordance.enabled === false) continue;
        lines.push(affordanceLine(affordance));
    }
    const routes = allowedRoutes(screen.level);
    if (routes.length > 0) lines.push(`nav ${routes.join(" ")}`);
    return lines.join("\n");
}

export function estimateTokens(snapshot: string): number {
    if (snapshot.length === 0) return 0;
    return snapshot
        .split("\n")
        .reduce((total, line) => total + Math.ceil(line.length / 4) + 1, 0);
}

export type SerializedSnapshot = {
    snapshot: string;
    tokens: number;
};

export function serializeFor(screen: SnapshotScreen, registry: AffordanceRegistry): SerializedSnapshot {
    const snapshot = snapshotFor(screen, registry);
    return { snapshot, tokens: estimateTokens(snapshot) };
}

export function assertTokenBudget(snapshot: string, budget: number): void {
    const tokens = estimateTokens(snapshot);
    if (tokens > budget) {
        throw new Error(`portrait uses ${tokens} estimated tokens, budget is ${budget}`);
    }
}

function lineKey(line: string): string {
    if (line.startsWith("@screen")) return "@screen";
    if (line.startsWith("nav ")) return "nav";
    const separator = line.indexOf(" ");
    if (separator < 0) return line;
    const second = line.indexOf(" ", separator + 1);
    return line.slice(separator + 1, second < 0 ? undefined : second);
}

export function diffSnapshots(before: string, after: string): string {
    if (before === after) return "";
    const beforeLines = before.length > 0 ? before.split("\n") : [];
    const afterLines = after.length > 0 ? after.split("\n") : [];
    const beforeByKey = new Map<string, string>();
    for (const line of beforeLines) beforeByKey.set(lineKey(line), line);
    const afterKeys = new Set(afterLines.map(lineKey));

    const output: string[] = [];
    const emitted = new Set<string>();
    let cursor = 0;

    for (const line of afterLines) {
        const key = lineKey(line);
        const previous = beforeByKey.get(key);
        if (previous === undefined) {
            output.push(`+ ${line}`);
            continue;
        }
        while (cursor < beforeLines.length) {
            const current = beforeLines[cursor]!;
            const currentKey = lineKey(current);
            if (currentKey === key) break;
            if (!afterKeys.has(currentKey) && !emitted.has(currentKey)) {
                output.push(`- ${current}`);
                emitted.add(currentKey);
            }
            cursor += 1;
        }
        cursor += 1;
        if (previous !== line) output.push(`~ ${line}`);
    }

    while (cursor < beforeLines.length) {
        const current = beforeLines[cursor]!;
        const currentKey = lineKey(current);
        if (!afterKeys.has(currentKey) && !emitted.has(currentKey)) {
            output.push(`- ${current}`);
            emitted.add(currentKey);
        }
        cursor += 1;
    }

    return output.join("\n");
}
