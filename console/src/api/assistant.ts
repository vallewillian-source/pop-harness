import { ApiError, request, requestFlow } from "./client";
import type { ExecutorAction } from "../assistant";

export type AssistantThreadStatus = "open" | "archived" | string;

export type AssistantThread = {
    id: string;
    title: string;
    status: AssistantThreadStatus;
    conversation_id: string;
    created_at: number;
    updated_at: number;
    version: number;
};

export type AssistantThreadList = {
    items: AssistantThread[];
    next_cursor: string | null;
};

export type AssistantRisk = "R1" | "R2" | "R3";

export type AssistantTrayKind = "ui" | "server";

export type AssistantTrayState = "pending" | "applied" | "stale" | "failed";

export type AssistantTrayItem = {
    id: string;
    thread_id: string;
    turn_id: string;
    kind: AssistantTrayKind | string;
    affordance_id: string | null;
    summary: string;
    diff: string | null;
    risk: AssistantRisk | string;
    destructive: boolean;
    state: AssistantTrayState | string;
    payload?: unknown;
    error: string | null;
    created_at: number;
    updated_at: number;
    applied_at: number | null;
    version: number;
};

export type AssistantTrayList = {
    items: AssistantTrayItem[];
    next_cursor: string | null;
};

export type AssistantResource = {
    kind: string;
    ref: string;
    title: string;
    subtitle?: string;
    meta?: string;
    urgent?: boolean;
};

export type AssistantUiResult = {
    call_id: string;
    outcome: "ok" | "unavailable" | "stale" | "refused" | "timeout";
    snapshot_diff?: string | null;
    error?: unknown;
};

export type AssistantStreamEvent =
    | { type: "message.start"; threadId: string; turnId: string; messageId: string }
    | { type: "message.text"; delta: string }
    | { type: "ui.request"; callId: string; actions: ExecutorAction[] }
    | { type: "tray.update"; threadId: string; items: AssistantTrayItem[] }
    | {
          type: "message.end";
          turnId: string;
          state: string;
          reason: string | null;
          resources?: AssistantResource[];
      }
    | { type: "error"; code: string; message: string };

export type AssistantToolEvent =
    | { type: "tool.start"; id: string; tool: string }
    | { type: "tool.end"; id: string; tool: string; state: string };

export type SendMessageOptions = {
    "signal"?: AbortSignal;
    "context"?: string;
    "onEvent": (event: AssistantStreamEvent) => void;
    "onTool"?: (event: AssistantToolEvent) => void;
};

const THREAD_LIMIT = 50;

function assistantPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/assistant`;
}

function threadPath(org: string, threadId: string): string {
    return `${assistantPath(org)}/threads/${encodeURIComponent(threadId)}`;
}

function turnPath(org: string, turnId: string): string {
    return `${assistantPath(org)}/turns/${encodeURIComponent(turnId)}`;
}

export function trayPath(org: string, threadId: string): string {
    return `${threadPath(org, threadId)}/tray`;
}

export async function listThreads(org: string): Promise<AssistantThreadList> {
    return request<AssistantThreadList>(`${assistantPath(org)}/threads?limit=${THREAD_LIMIT}`);
}

export async function createThread(
    org: string,
    title?: string,
    signal?: AbortSignal,
): Promise<AssistantThread> {
    const body = title === undefined ? {} : { title: title };
    return request<AssistantThread>(`${assistantPath(org)}/threads`, {
        method: "POST",
        body: JSON.stringify(body),
        signal,
    });
}

export async function renameThread(
    org: string,
    threadId: string,
    title: string,
    version: number,
): Promise<AssistantThread> {
    return request<AssistantThread>(threadPath(org, threadId), {
        method: "PATCH",
        headers: { "if-match": String(version) },
        body: JSON.stringify({ title: title }),
    });
}

export async function archiveThread(
    org: string,
    threadId: string,
    version: number,
): Promise<AssistantThread> {
    return request<AssistantThread>(threadPath(org, threadId), {
        method: "PATCH",
        headers: { "if-match": String(version) },
        body: JSON.stringify({ status: "archived" }),
    });
}

export async function deleteThread(
    org: string,
    threadId: string,
    signal?: AbortSignal,
): Promise<void> {
    await request<unknown>(threadPath(org, threadId), { method: "DELETE", signal });
}

export async function listTray(org: string, threadId: string): Promise<AssistantTrayList> {
    return request<AssistantTrayList>(trayPath(org, threadId));
}

export type NewTrayItem = {
    summary: string;
    diff?: string | null;
    risk: AssistantRisk;
    destructive: boolean;
    affordanceId?: string | null;
    turnId?: string | null;
    payload?: unknown;
};

export async function createTrayItem(
    org: string,
    threadId: string,
    item: NewTrayItem,
): Promise<AssistantTrayItem> {
    return request<AssistantTrayItem>(trayPath(org, threadId), {
        method: "POST",
        body: JSON.stringify({
            kind: "ui",
            summary: item.summary,
            payload: item.payload ?? {},
            risk: item.risk,
            destructive: item.destructive,
            affordance_id: item.affordanceId ?? null,
            diff: item.diff ?? null,
            turn_id: item.turnId ?? null,
        }),
    });
}

export async function deleteTrayItem(
    org: string,
    threadId: string,
    itemId: string,
): Promise<void> {
    await request<unknown>(`${trayPath(org, threadId)}/${encodeURIComponent(itemId)}`, {
        method: "DELETE",
    });
}

export type ApproveTrayResult = {
    thread_id: string;
    applied: number;
    stale: number;
    items: AssistantTrayItem[];
};

export async function approveTray(
    org: string,
    threadId: string,
    items: string[],
    authTime?: number | null,
): Promise<ApproveTrayResult> {
    const body: { items: string[]; auth_time?: number } = { items: items };
    if (authTime !== undefined && authTime !== null) body.auth_time = authTime;
    return request<ApproveTrayResult>(`${trayPath(org, threadId)}/approve`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export function newClientMessageId(): string {
    if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
        return crypto.randomUUID();
    }
    return `msg-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

type AssistantFrame = { name: string; data: Record<string, unknown> };

function readFrame(frame: string): AssistantFrame | null {
    let name = "message";
    const dataLines: string[] = [];
    for (const line of frame.split("\n")) {
        if (line === "" || line.startsWith(":")) continue;
        const separator = line.indexOf(":");
        const field = separator === -1 ? line : line.slice(0, separator);
        let value = separator === -1 ? "" : line.slice(separator + 1);
        if (value.startsWith(" ")) value = value.slice(1);
        if (field === "event") name = value;
        else if (field === "data") dataLines.push(value);
    }
    const raw = dataLines.join("\n");
    if (raw === "") return null;
    try {
        return { name, data: JSON.parse(raw) as Record<string, unknown> };
    } catch {
        return null;
    }
}

export function parseAssistantToolFrame(frame: string): AssistantToolEvent | null {
    const read = readFrame(frame);
    if (read === null) return null;
    const id = String(read.data["id"] ?? "");
    const tool = String(read.data["tool"] ?? "");
    if (read.name === "tool.start") return { type: "tool.start", id, tool };
    if (read.name === "tool.end") return { type: "tool.end", id, tool, state: String(read.data["state"] ?? "") };
    return null;
}

export function parseAssistantFrame(frame: string): AssistantStreamEvent | null {
    const read = readFrame(frame);
    if (read === null) return null;
    const { name, data } = read;
    switch (name) {
        case "message.start":
            return {
                type: "message.start",
                threadId: String(data["thread_id"] ?? ""),
                turnId: String(data["turn_id"] ?? ""),
                messageId: String(data["message_id"] ?? ""),
            };
        case "message.text":
            return { type: "message.text", delta: String(data["delta"] ?? "") };
        case "ui.request":
            return {
                type: "ui.request",
                callId: String(data["call_id"] ?? ""),
                actions: Array.isArray(data["actions"])
                    ? (data["actions"] as ExecutorAction[])
                    : [],
            };
        case "tray.update":
            return {
                type: "tray.update",
                threadId: String(data["thread_id"] ?? ""),
                items: Array.isArray(data["items"]) ? (data["items"] as AssistantTrayItem[]) : [],
            };
        case "message.end":
            return {
                type: "message.end",
                turnId: String(data["turn_id"] ?? ""),
                state: String(data["state"] ?? "done"),
                reason: typeof data["reason"] === "string" ? data["reason"] : null,
                resources: Array.isArray(data["resources"])
                    ? (data["resources"] as AssistantResource[])
                    : undefined,
            };
        case "error":
            return {
                type: "error",
                code: String(data["code"] ?? "error"),
                message: String(data["message"] ?? ""),
            };
        default:
            return null;
    }
}

export async function readAssistantFlow(
    body: ReadableStream<Uint8Array>,
    onEvent: (event: AssistantStreamEvent) => void,
    signal?: AbortSignal,
    onTool?: (event: AssistantToolEvent) => void,
): Promise<void> {
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let pending = "";

    const deliver = (frame: string) => {
        const event = parseAssistantFrame(frame);
        if (event) {
            onEvent(event);
            return;
        }
        const tool = onTool === undefined ? null : parseAssistantToolFrame(frame);
        if (tool !== null) onTool?.(tool);
    };

    for (;;) {
        if (signal?.aborted) {
            await reader.cancel().catch(() => undefined);
            throw new DOMException("turn cancelled by the operator", "AbortError");
        }
        const { done, value } = await reader.read();
        if (done) break;
        pending += decoder.decode(value, { stream: true }).replace(/\r\n?/g, "\n");
        let limit = pending.indexOf("\n\n");
        while (limit !== -1) {
            const frame = pending.slice(0, limit);
            pending = pending.slice(limit + 2);
            deliver(frame);
            limit = pending.indexOf("\n\n");
        }
    }

    pending += decoder.decode().replace(/\r\n?/g, "\n");
    if (pending.trim()) deliver(pending);
}

export async function sendMessage(
    org: string,
    threadId: string,
    text: string,
    clientMessageId: string,
    options: SendMessageOptions,
): Promise<void> {
    const context = options["context"]?.trim() ?? "";
    const payload = context === "" ? text : `${context}\n\n${text}`;
    const response = await requestFlow(`${threadPath(org, threadId)}/messages`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ text: payload, client_message_id: clientMessageId }),
        signal: options["signal"],
    });
    if (!response.body) {
        throw new ApiError(response.status, "without_flow", "the assistant answered without a stream");
    }
    await readAssistantFlow(response.body, options["onEvent"], options["signal"], options["onTool"]);
}

export async function cancelTurn(org: string, turnId: string): Promise<void> {
    await request<unknown>(`${turnPath(org, turnId)}/cancel`, { method: "POST" });
}

export async function sendUiResults(
    org: string,
    turnId: string,
    result: AssistantUiResult,
    signal?: AbortSignal,
): Promise<void> {
    await request<unknown>(`${turnPath(org, turnId)}/ui-results`, {
        method: "POST",
        body: JSON.stringify(result),
        signal,
    });
}

export function isReauthRequired(error: unknown): boolean {
    return error instanceof ApiError && error.status === 403 && error.code === "reauth_required";
}
