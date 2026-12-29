
import { translate } from "../i18n";
import { ApiError, request, requestFlow } from "./client";

export const LIMIT_FILE_BYTES = 16 * 1024 * 1024;

export const LIMIT_CONVERSATIONS = 50;

export const LATE_MESSAGE_POLL_INTERVAL_MS = 1500;

export const LATE_MESSAGE_POLL_MAX_ATTEMPTS = 20;

export type TestConversationStatus = "open" | "transferred" | "closed" | string;

export type TestConversation = {
    id: string;
    org_id: string;
    agent_id: string;
    channel: string;
    status: TestConversationStatus;
    summary: string | null;
    version: number;
    message_count: number;
    answered_turns?: number;
    last_turn_state?: string | null;
    created_at: number;
    updated_at: number;
    last_message_at: number | null;
};

export type TestAttachment = {
    id: string;
    name: string;
    mime: string;
    size_bytes: number;
    sha256: string;
    extraction_status: string;
    has_text: boolean;
};

export type TestMessage = {
    id: string;
    conversation_id: string;
    direction: "in" | "out" | string;
    role: string;
    text: string | null;
    attachments: TestAttachment[];
    turn_id: string | null;
    created_at: number;
};

export type TestSentFile = {
    id: string;
    turn_id: string;
    seq: number;
    "file_id": string;
    name: string;
    mime: string;
    size_bytes: number;
    sha256: string;
    state: string;
    created_at: number;
};

export type TestTurn = {
    id: string;
    state: string;
    jev: unknown;
    retrieved: unknown;
    tools: unknown;
    tool_calls?: unknown;
    timings: unknown;
    input_tokens: number | null;
    output_tokens: number | null;
    cost_micros: number | null;
    error: string | null;
    files_out: TestSentFile[];
    started_at: number;
    finished_at: number | null;
};

export type TestHistory = {
    conversation: TestConversation;
    messages: TestMessage[];
    turns: TestTurn[];
};

export type TestConversationList = {
    items: TestConversation[];
    next_cursor: string | null;
};

export type TurnEventName =
    | "mensagem"
    | "inicio"
    | "texto"
    | "base"
    | "ferramenta"
    | "transferencia"
    | "fim"
    | "erro";

export type TurnEvent = {
    kind: TurnEventName;
    id: string | null;
    data: unknown;
};

export type TestMessageEventData = {
    conversation_id?: string;
    message_id?: string;
    text?: string;
    attachments?: unknown;
    reopened?: boolean;
};

export type ClientMessage = {
    text: string;
    files: File[];
};

const EVENT_NAMES = new Set<string>([
    "mensagem",
    "inicio",
    "texto",
    "base",
    "ferramenta",
    "transferencia",
    "fim",
    "erro",
]);

function conversationsPath(org: string, agent: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/test-chat`;
}

export async function listTestConversations(
    org: string,
    agent: string,
    cursor?: string | null,
): Promise<TestConversationList> {
    const after = cursor ? `&cursor=${encodeURIComponent(cursor)}` : "";
    return request<TestConversationList>(
        `${conversationsPath(org, agent)}?limit=${LIMIT_CONVERSATIONS}${after}`,
    );
}

export async function createTestConversation(org: string, agent: string): Promise<TestConversation> {
    return request<TestConversation>(conversationsPath(org, agent), { method: "POST" });
}

export async function getTestHistory(
    org: string,
    agent: string,
    conversation: string,
): Promise<TestHistory> {
    return request<TestHistory>(
        `${conversationsPath(org, agent)}/${encodeURIComponent(conversation)}`,
    );
}

export async function reopenTestConversation(
    org: string,
    agent: string,
    conversation: string,
    version: number,
): Promise<TestConversation> {
    return request<TestConversation>(
        `${conversationsPath(org, agent)}/${encodeURIComponent(conversation)}/reopen`,
        { method: "POST", headers: { "if-match": String(version) } },
    );
}

export async function sendTestMessage(
    org: string,
    agent: string,
    conversation: string,
    message: ClientMessage,
    options: { "signal"?: AbortSignal; "onEvent": (event: TurnEvent) => void },
): Promise<void> {
    const body = new FormData();
    const text = message.text.trim();
    if (text) {
        body.append("text", text);
    }
    for (const file of message.files) {
        body.append("file", file, file.name);
    }

    const response = await requestFlow(
        `${conversationsPath(org, agent)}/${encodeURIComponent(conversation)}/messages`,
        { method: "POST", body: body, signal: options["signal"] },
    );
    if (!response.body) {
        throw new ApiError(response.status, "without_flow", translate("testChat.streamWithoutEvents"));
    }
    await readFlow(response.body, options["onEvent"], options["signal"]);
}

export function parseFrame(frame: string): TurnEvent | null {
    let name = "message";
    let id: string | null = null;
    const dataLines: string[] = [];

    for (const line of frame.split("\n")) {
        if (line === "" || line.startsWith(":")) continue;
        const separator = line.indexOf(":");
        const field = separator === -1 ? line : line.slice(0, separator);
        let value = separator === -1 ? "" : line.slice(separator + 1);
        if (value.startsWith(" ")) value = value.slice(1);
        if (field === "event") name = value;
        else if (field === "id") id = value;
        else if (field === "data") dataLines.push(value);
    }

    if (!EVENT_NAMES.has(name)) return null;

    const raw = dataLines.join("\n");
    let data: unknown = raw;
    if (raw) {
        try {
            data = JSON.parse(raw) as unknown;
        } catch {
            data = raw;
        }
    }
    return { kind: name as TurnEventName, id, data };
}

export async function readFlow(
    body: ReadableStream<Uint8Array>,
    onEvent: (event: TurnEvent) => void,
    signal?: AbortSignal,
): Promise<void> {
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let pending = "";

    const deliver = (frame: string) => {
        const event = parseFrame(frame);
        if (event) onEvent(event);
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
