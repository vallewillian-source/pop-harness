
import { translate } from "../i18n";
import { formatCurrency, formatNumber } from "../i18n/format";
import { GATE_DESCRIPTION, type IdGate } from "./modelJev";

export type GateDecision = {
    gate: string;
    "choice": string | null;
    "jevChoice": string | null;
    "origin": string | null;
    "confidence": number | null;
    "margin": number | null;
    reason: string | null;
    ms: number | null;
    tokens: number | null;
};

export type JevCall = {
    "questions": number | null;
    "decidedByCache": number | null;
    ms: number | null;
    tokens: number | null;
    "input": number | null;
    output: number | null;
    total: number | null;
    "failure": string | null;
};

export type ReviewG6 = {
    "choice": string | null;
    "confidence": number | null;
    regenerou: boolean;
    "secondChoice": string | null;
    "responseSafe": boolean;
};

export type TurnJev = {
    "call": JevCall | null;
    "decisions": GateDecision[];
    "review": ReviewG6 | null;
};

export type TurnExcerpt = {
    item: string | null;
    "title": string;
    "group": string;
    text: string;
    "similarity": number | null;
    "relevance": number | null;
};

export type TurnProduct = {
    "product": string | null;
    name: string;
    "priceText": string | null;
    "priceCents": number | null;
    "unit": string;
    "conditions": string;
};

export type TurnRetrieved = {
    "excerpts": TurnExcerpt[];
    "products": TurnProduct[];
};

export type TurnTimings = {
    "queueMs": number | null;
    "buildMs": number | null;
    "firstTextMs": number | null;
    totalMs: number | null;
    "roundsTool": number | null;
    model: string | null;
    "reasonEnd": string | null;
};

type JsonObject = Record<string, unknown>;

function isObject(value: unknown): value is JsonObject {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function number(value: unknown): number | null {
    return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function text(value: unknown): string | null {
    return typeof value === "string" && value.trim() !== "" ? value : null;
}

function logico(value: unknown): boolean {
    return value === true;
}

function list(value: unknown): unknown[] {
    return Array.isArray(value) ? value : [];
}

export function readTurnJev(value: unknown): TurnJev | null {
    if (!isObject(value)) return null;

    const rawCall = isObject(value["call"]) ? value["call"] : null;
    const usage = rawCall && isObject(rawCall.usage) ? rawCall.usage : null;
    const call: JevCall | null = rawCall
        ? {
              "questions": number(rawCall["questions"]),
              "decidedByCache": number(rawCall["decided_by_cache"]),
              ms: number(rawCall.ms),
              tokens: number(rawCall.tokens),
              "input": usage ? number(usage["entry"]) : null,
              output: usage ? number(usage.output) : null,
              total: usage ? number(usage.total) : null,
              "failure": text(rawCall["failure"]),
          }
        : null;

    const decisions: GateDecision[] = list(value["decisions"])
        .filter(isObject)
        .map((item) => ({
            gate: text(item.gate) ?? translate("testChat.unknownGate"),
            "choice": text(item["choice"]),
            "jevChoice": text(item["jev_choice"]),
            "origin": text(item["origin"]),
            "confidence": number(item["confidence"]),
            "margin": number(item["margin"]),
            reason: text(item["reason"]),
            ms: number(item.ms),
            tokens: number(item.tokens),
        }));

    const rawReview = isObject(value["revision"]) ? value["revision"] : null;
    const review: ReviewG6 | null = rawReview
        ? {
              "choice": text(rawReview["choice"]),
              "confidence": number(rawReview["confidence"]),
              regenerou: logico(rawReview.regenerou),
              "secondChoice": text(rawReview["second_choice"]),
              "responseSafe": logico(rawReview["response_safe"]),
          }
        : null;

    if (!call && decisions.length === 0 && !review) return null;
    return { "call": call, "decisions": decisions, "review": review };
}

export function readTurnRetrieved(value: unknown): TurnRetrieved {
    const excerpts: TurnExcerpt[] = [];
    const products: TurnProduct[] = [];
    for (const item of list(value)) {
        if (!isObject(item)) continue;
        if (item.kind === "product") {
            products.push({
                "product": text(item["product"]),
                name: text(item.name) ?? translate("testChat.productWithoutName"),
                "priceText": text(item["price_text"]),
                "priceCents": number(item["price_cents"]),
                "unit": text(item["unit"]) ?? "",
                "conditions": text(item["conditions"]) ?? "",
            });
        } else if (
            item.kind === "passage" ||
            text(item["title"]) !== null ||
            text(item["titulo"]) !== null
        ) {
            const title = text(item["title"]) ?? text(item["titulo"]);
            if (title === null) continue;
            excerpts.push({
                item: text(item["item"]),
                title,
                "group": text(item["group"]) ?? text(item["grupo"]) ?? "",
                text: text(item.text) ?? "",
                "similarity": number(item["similarity"]) ?? number(item["similaridade"]),
                "relevance": number(item["relevance"]) ?? number(item["relevancia"]),
            });
        }
    }
    return { "excerpts": excerpts, "products": products };
}

export function readTurnTools(value: unknown): string[] {
    return list(value).filter((item): item is string => typeof item === "string" && item !== "");
}

export type ToolCall = {
    name: string;
    "round": number | null;
    order: number | null;
    state: "executed" | "refused" | "not_recorded";
    reason: string | null;
    "durationMs": number | null;
    "arguments": string | null;
    result: string | null;
};

export function readToolCalls(value: unknown): ToolCall[] {
    const calls: ToolCall[] = [];
    for (const item of list(value)) {
        if (!isObject(item)) continue;
        const name = text(item.name);
        if (name === null) continue;
        const state =
            item.state === "executed" || item.state === "refused" ? item.state : "not_recorded";
        calls.push({
            name,
            "round": number(item["round"]),
            order: number(item.order),
            state,
            reason: state === "refused" ? text(item["reason"]) : null,
            "durationMs": number(item["duration_ms"]),
            "arguments": text(item["arguments"]),
            result: text(item["result"]),
        });
    }
    return calls.sort((a, b) => (a["round"] ?? 0) - (b["round"] ?? 0) || (a.order ?? 0) - (b.order ?? 0));
}

export function refusalReasonLabel(reason: string | null): string {
    switch (reason) {
        case "not_enabled":
            return translate("testChat.reasonNotEnabled");
        case "unknown":
            return translate("testChat.reasonUnknownTool");
        case "argument_invalid":
            return translate("testChat.reasonInvalidArgument");
        case "execution_error":
            return translate("testChat.reasonExecutionError");
        case "call_limit":
            return translate("testChat.reasonCallLimit");
        case "outside_turn":
            return translate("testChat.reasonOutOfTurn");
        case null:
            return translate("testChat.reasonNotRecorded");
        default:
            return reason;
    }
}

export function formatToolDuration(ms: number | null): string {
    if (ms === null) return translate("testChat.durationNotRecorded");
    if (ms === 0) return translate("testChat.durationUnderOneMs");
    return formatMs(ms);
}

export function formatToolContent(text: string): string {
    if (!/^\s*[[{]/.test(text) || /\d{16,}/.test(text)) return text;
    try {
        JSON.parse(text);
    } catch {
        return text;
    }
    const items = tokensJson(text);
    let output = "";
    let level = 0;
    const newLine = () => `\n${"  ".repeat(level)}`;
    items.forEach((item, index) => {
        const previous = index > 0 ? items[index - 1] : undefined;
        if (item === "," || item === ":") {
            output += item;
            return;
        }
        if (item === "}" || item === "]") {
            if (previous === "{" || previous === "[") {
                output += item;
            } else {
                level -= 1;
                output += `${newLine()}${item}`;
            }
            return;
        }
        if (previous === ":") output += " ";
        else if (previous === ",") output += newLine();
        else if (previous === "{" || previous === "[") {
            level += 1;
            output += newLine();
        }
        output += item;
    });
    return output;
}

function tokensJson(text: string): string[] {
    const items: string[] = [];
    let i = 0;
    while (i < text.length) {
        const character = text[i] as string;
        if (/\s/.test(character)) {
            i += 1;
        } else if (character === '"') {
            let end = i + 1;
            let escapado = false;
            while (end < text.length) {
                const current = text[end];
                if (escapado) escapado = false;
                else if (current === "\\") escapado = true;
                else if (current === '"') break;
                end += 1;
            }
            items.push(text.slice(i, end + 1));
            i = end + 1;
        } else if ("{}[],:".includes(character)) {
            items.push(character);
            i += 1;
        } else {
            let end = i;
            while (end < text.length && !/[\s"{}[\],:]/.test(text[end] as string)) end += 1;
            items.push(text.slice(i, end));
            i = end;
        }
    }
    return items;
}

export function countTools(names: string[]): Array<{ name: string; "times": number }> {
    const count = new Map<string, number>();
    for (const name of names) count.set(name, (count.get(name) ?? 0) + 1);
    return [...count.entries()].map(([name, times]) => ({ name, "times": times }));
}

export function readTurnTimings(value: unknown): TurnTimings | null {
    if (!isObject(value)) return null;
    return {
        "queueMs": number(value["queue_ms"]),
        "buildMs": number(value["assembly_ms"]),
        "firstTextMs": number(value["first_text_ms"]),
        totalMs: number(value["total_ms"]),
        "roundsTool": number(value["tool_rounds"]),
        model: text(value["model"]),
        "reasonEnd": text(value["end_reason"]),
    };
}

export function gateTitle(gate: string): string {
    const key = gate as IdGate;
    return GATE_DESCRIPTION[key]?.["title"] ?? gate.toUpperCase();
}

export function originLabel(origin: string | null): string {
    switch (origin) {
        case "jev":
            return translate("testChat.originJev");
        case "cache":
            return translate("testChat.originCache");
        case "fallback":
            return translate("testChat.originFallback");
        default:
            return translate("testChat.notRecorded");
    }
}

export function endReasonLabel(reason: string | null): string {
    switch (reason) {
        case "completed":
            return translate("testChat.endCompleted");
        case "tool_calls":
            return translate("testChat.endToolCalls");
        case "token_limit":
            return translate("testChat.endTokenLimit");
        case null:
            return translate("testChat.notRecorded");
        default:
            return reason;
    }
}

export function formatConfidence(value: number | null): string {
    if (value === null) return translate("testChat.notRecorded");
    return `${formatNumber(Math.round(value * 100))}%`;
}

export function formatMargin(value: number | null): string {
    if (value === null) return translate("testChat.notRecorded");
    return `${formatNumber(value * 100, { minimumFractionDigits: 1, maximumFractionDigits: 1 })}%`;
}

export function formatMs(value: number | null): string {
    if (value === null) return translate("testChat.notRecorded");
    return translate("testChat.milliseconds", { value: formatNumber(value) });
}

export function formatTokens(value: number | null): string {
    if (value === null) return translate("testChat.notRecorded");
    return translate("testChat.tokenCount", { value: formatNumber(value) });
}

export function formatCostMicros(value: number | null): string {
    if (value === null || value === 0) return translate("testChat.costNotCalculated");
    return translate("testChat.costMicros", { value: formatNumber(value) });
}

export function formatPriceCents(cents: number | null): string | null {
    if (cents === null) return null;
    return formatCurrency(cents / 100, "BRL");
}

export function turnDuration(
    start: number,
    end: number | null,
    timings: TurnTimings | null,
): number | null {
    if (timings && timings.totalMs !== null) return timings.totalMs;
    if (end === null) return null;
    return Math.max(0, end - start);
}

export function turnStateLabel(state: string): string {
    switch (state) {
        case "done":
            return translate("testChat.stateDone");
        case "failed":
            return translate("testChat.stateFailed");
        case "skipped":
            return translate("testChat.stateSkipped");
        case "running":
            return translate("testChat.stateRunning");
        default:
            return state;
    }
}

export function phraseForStateWithoutResponse(state: string): string {
    switch (state) {
        case "failed":
            return translate("testChat.noResponseFailed");
        case "skipped":
            return translate("testChat.noResponseSkipped");
        case "done":
            return translate("testChat.noResponseDone");
        case "running":
            return translate("testChat.noResponseRunning");
        default:
            return translate("testChat.noResponseDefault");
    }
}

export type RegistryItem<M, T> = { kind: "message"; message: M } | { kind: "turn"; turn: T };

export function interleaveTurns<M extends { created_at: number }, T extends { started_at: number }>(
    messages: M[],
    turns: T[],
): RegistryItem<M, T>[] {
    const ordenados = [...turns].sort((a, b) => a.started_at - b.started_at);
    const output: RegistryItem<M, T>[] = [];
    let next = 0;
    for (const message of messages) {
        let turn = ordenados[next];
        while (turn !== undefined && turn.started_at < message.created_at) {
            output.push({ kind: "turn", turn });
            next += 1;
            turn = ordenados[next];
        }
        output.push({ kind: "message", message });
    }
    for (const turn of ordenados.slice(next)) {
        output.push({ kind: "turn", turn });
    }
    return output;
}
