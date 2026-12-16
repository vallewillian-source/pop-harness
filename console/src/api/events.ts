import { ApiError, requestFlow } from "./client";

export const ORG_EVENT_MESSAGE_CREATED = "message.created";
export const ORG_EVENT_CONVERSATION_UPDATED = "conversation.updated";
export const ORG_EVENT_ASSIGNMENT_CHANGED = "assignment.changed";
export const ORG_EVENT_READ_UPDATED = "read.updated";
export const ORG_EVENT_MESSAGE_REACTIONS = "message.reactions";
export const ORG_EVENT_CONVERSATION_AVATAR = "conversation.avatar";
export const ORG_EVENT_AGENT_AVATAR = "agent.avatar";

export type ReactionEventRef = {
    conversationId: string;
    messageId: string;
    revision: number;
};

export type AvatarEventRef = {
    conversationId: string;
    kind: "contact" | "account";
    version: string | null;
};

export function parseAvatarEvent(event: OrgEvent): AvatarEventRef | null {
    if (event.kind !== ORG_EVENT_CONVERSATION_AVATAR) return null;
    const conversationId = event.conversationId;
    if (typeof conversationId !== "string" || conversationId === "") return null;
    const rawPayload = event.data["payload"];
    const payload = isPlainObject(rawPayload) ? rawPayload : event.data;
    const kind = payload["kind"];
    if (kind !== "contact" && kind !== "account") return null;
    const rawVersion = payload["version"];
    if (rawVersion === null) {
        return { conversationId, kind, version: null };
    }
    if (typeof rawVersion !== "string" || rawVersion === "") return null;
    return { conversationId, kind, version: rawVersion };
}

export type AgentAvatarEventRef = {
    agentId: string;
    avatarVersion: string | null;
    avatarBorderColor: string | null;
};

export function parseAgentAvatarEvent(event: OrgEvent): AgentAvatarEventRef | null {
    if (event.kind !== ORG_EVENT_AGENT_AVATAR) return null;
    const rawPayload = event.data["payload"];
    const payload = isPlainObject(rawPayload) ? rawPayload : event.data;
    const agentId = payload["agent_id"];
    if (typeof agentId !== "string" || agentId === "") return null;
    const rawVersion = payload["avatar_version"];
    let avatarVersion: string | null;
    if (rawVersion === null || rawVersion === undefined) {
        avatarVersion = null;
    } else if (typeof rawVersion === "string" && rawVersion !== "") {
        avatarVersion = rawVersion;
    } else {
        return null;
    }
    const rawColor = payload["avatar_border_color"];
    let avatarBorderColor: string | null;
    if (rawColor === null || rawColor === undefined) {
        avatarBorderColor = null;
    } else if (typeof rawColor === "string" && rawColor !== "") {
        avatarBorderColor = rawColor;
    } else {
        return null;
    }
    return { agentId, avatarVersion, avatarBorderColor };
}

export function parseReactionEvent(event: OrgEvent): ReactionEventRef | null {
    if (event.kind !== ORG_EVENT_MESSAGE_REACTIONS) return null;
    const conversationId = event.data["conversation_id"];
    const messageId = event.data["message_id"];
    const revision = event.data["revision"];
    if (typeof conversationId !== "string" || conversationId === "") return null;
    if (event.conversationId !== null && event.conversationId !== conversationId) return null;
    if (typeof messageId !== "string" || messageId === "") return null;
    if (typeof revision !== "number" || !Number.isSafeInteger(revision) || revision < 0) {
        return null;
    }
    return { conversationId, messageId, revision };
}

export const BASE_RETRY_MS = 500;
export const MAX_RETRY_MS = 30_000;

export type OrgEventData = Record<string, unknown>;

const ENVELOPE_FIELDS = ["seq", "kind", "conversation_id", "created_at"] as const;

function isPlainObject(value: unknown): value is OrgEventData {
    return value !== null && typeof value === "object" && !Array.isArray(value);
}

export type OrgEvent = {
    id: number;
    kind: string;
    conversationId: string | null;
    data: OrgEventData;
};

export type StreamDelay = (delayMs: number, signal: AbortSignal) => Promise<void>;

export type OrgEventsStreamOptions = {
    cursor?: number | null;
    signal?: AbortSignal;
    onEvent: (event: OrgEvent) => void;
    onOpen?: () => void;
    onRetry?: (info: { attempt: number; delayMs: number; error: unknown }) => void;
    maxDelayMs?: number;
    delay?: StreamDelay;
};

export function eventsPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/events`;
}

export function backoffDelay(attempt: number, maxDelayMs: number = MAX_RETRY_MS): number {
    const safeAttempt = Math.max(0, Math.trunc(attempt));
    const growth = BASE_RETRY_MS * 2 ** Math.min(safeAttempt, 16);
    return Math.min(growth, Math.max(BASE_RETRY_MS, maxDelayMs));
}

export function parseOrgEventFrame(frame: string): OrgEvent | null {
    let id: string | null = null;
    let kind = "message";
    let hasData = false;
    const dataLines: string[] = [];

    for (const line of frame.split("\n")) {
        if (line === "" || line.startsWith(":")) continue;
        const separator = line.indexOf(":");
        const field = separator === -1 ? line : line.slice(0, separator);
        let value = separator === -1 ? "" : line.slice(separator + 1);
        if (value.startsWith(" ")) value = value.slice(1);
        if (field === "id") id = value;
        else if (field === "event") kind = value;
        else if (field === "data") {
            dataLines.push(value);
            hasData = true;
        }
    }

    if (!hasData || id === null || id.trim() === "") return null;
    const sequence = Number(id.trim());
    if (!Number.isSafeInteger(sequence) || sequence < 0) return null;

    const raw = dataLines.join("\n");
    let data: OrgEventData = {};
    if (raw.trim() !== "") {
        try {
            const parsed: unknown = JSON.parse(raw);
            if (isPlainObject(parsed)) {
                data = parsed;
                const payload = parsed["payload"];
                if (isPlainObject(payload)) {
                    data = { ...parsed, ...payload };
                    for (const field of ENVELOPE_FIELDS) {
                        if (parsed[field] !== undefined) data[field] = parsed[field];
                    }
                }
            }
        } catch {
            data = {};
        }
    }

    const conversation = data["conversation_id"];
    return {
        id: sequence,
        kind,
        conversationId: typeof conversation === "string" ? conversation : null,
        data,
    };
}

export async function readOrgEvents(
    body: ReadableStream<Uint8Array>,
    onEvent: (event: OrgEvent) => void,
    signal?: AbortSignal,
): Promise<void> {
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let pending = "";

    const cancel = () => {
        void reader.cancel().catch(() => undefined);
    };
    signal?.addEventListener("abort", cancel, { once: true });

    const deliver = (frame: string) => {
        const event = parseOrgEventFrame(frame);
        if (event !== null) onEvent(event);
    };

    try {
        for (;;) {
            if (signal?.aborted) {
                cancel();
                return;
            }
            const { done, value } = await reader.read();
            if (signal?.aborted) {
                cancel();
                return;
            }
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
    } finally {
        signal?.removeEventListener("abort", cancel);
    }
}

function terminalStatus(status: number): boolean {
    return status === 400 || status === 401 || status === 403 || status === 404 || status === 405;
}

function terminalFailure(error: unknown): boolean {
    return error instanceof ApiError && error.status !== 0 && terminalStatus(error.status);
}

export function pause(delayMs: number, signal: AbortSignal): Promise<void> {
    return new Promise((resolve) => {
        if (signal.aborted) {
            resolve();
            return;
        }
        const finish = () => {
            globalThis.clearTimeout(timer);
            signal.removeEventListener("abort", finish);
            resolve();
        };
        const timer = globalThis.setTimeout(finish, delayMs);
        signal.addEventListener("abort", finish, { once: true });
    });
}

export async function streamOrgEvents(
    org: string,
    options: OrgEventsStreamOptions,
): Promise<void> {
    const signal = options.signal ?? new AbortController().signal;
    const wait = options.delay ?? pause;
    const maxDelayMs = options.maxDelayMs ?? MAX_RETRY_MS;
    let cursor = options.cursor ?? null;
    let attempt = 0;

    while (!signal.aborted) {
        let error: unknown = null;
        try {
            const headers = new Headers();
            if (cursor !== null) headers.set("last-event-id", String(cursor));
            const response = await requestFlow(eventsPath(org), {
                method: "GET",
                headers: headers,
                signal: signal,
            });
            if (!response.body) {
                throw new ApiError(
                    response.status,
                    "without_events",
                    "the event feed answered without a stream",
                );
            }
            options.onOpen?.();
            await readOrgEvents(
                response.body,
                (event) => {
                    cursor = event.id;
                    attempt = 0;
                    options.onEvent(event);
                },
                signal,
            );
        } catch (failure) {
            if (signal.aborted) return;
            if (failure instanceof DOMException && failure.name === "AbortError") return;
            if (terminalFailure(failure)) throw failure;
            error = failure;
        }

        if (signal.aborted) return;
        const delayMs = backoffDelay(attempt, maxDelayMs);
        attempt += 1;
        options.onRetry?.({ attempt: attempt, delayMs: delayMs, error: error });
        await wait(delayMs, signal);
    }
}
