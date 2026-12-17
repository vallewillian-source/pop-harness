import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { randomBytes } from "node:crypto";

export type OutboundRecord = {
    kind: string;
    instance: string;
    number?: string;
    text?: string;
    reaction?: string;
    caption?: string;
    fileName?: string;
    mimetype?: string;
    mediatype?: string;
    presence?: string;
    key?: Record<string, unknown>;
    body: Record<string, unknown>;
    receivedAt: string;
};

export type WebhookCapture = {
    url: string;
    headers: Record<string, string>;
};

type InboundBase = {
    jid?: string;
    id?: string;
    fromMe?: boolean;
    pushName?: string;
    participant?: string;
    participantAlt?: string;
    timestampSeconds?: number;
};

export type InboundTextOptions = InboundBase & { text: string };

export type InboundMediaOptions = InboundBase & {
    mimetype?: string;
    fileName?: string;
    caption?: string;
    base64?: string;
    bytes?: Uint8Array;
    url?: string;
    width?: number;
    height?: number;
};

export type InboundReactionOptions = InboundBase & {
    targetId: string;
    targetFromMe?: boolean;
    emoji?: string;
    text?: string;
    senderTimestampMs?: number;
};

export type EvolutionSink = {
    url: string;
    apiKey: string;
    open(instance: string): Promise<void>;
    webhook(instance: string): Promise<WebhookCapture>;
    outbound(instance: string): Promise<OutboundRecord[]>;
    inbound: {
        text(instance: string, options: InboundTextOptions): Promise<void>;
        image(instance: string, options?: InboundMediaOptions): Promise<void>;
        document(instance: string, options?: InboundMediaOptions): Promise<void>;
        reaction(instance: string, options: InboundReactionOptions): Promise<void>;
    };
    stop(): Promise<void>;
};

const QR_BASE64 =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
const QR_TEXT = "e2e-qr-code";
const PROFILE_PICTURE_URL = "https://e2e.invalid/profile.png";
const OWNER_JID = "5511000000001@s.whatsapp.net";
const DEFAULT_JID = "5511000000099@s.whatsapp.net";
const DOCUMENT_BASE64 = Buffer.from("%PDF-1.4\n%%EOF\n").toString("base64");

type InstanceState = {
    name: string;
    state: "connecting" | "open" | "close";
    webhook?: WebhookCapture & { events: string[] };
    settings?: Record<string, unknown>;
    outbound: OutboundRecord[];
    reactions: Record<string, unknown>[];
    mediaByMessageId: Map<string, { base64: string; mimetype: string; fileName?: string }>;
};

function asRecord(value: unknown): Record<string, unknown> {
    return value !== null && typeof value === "object" && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : {};
}

function asString(value: unknown): string {
    return typeof value === "string" ? value : "";
}

function nowSeconds(): number {
    return Math.floor(Date.now() / 1000);
}

function jidForNumber(number: string): string {
    if (number.includes("@")) {
        return number;
    }
    const digits = number.replace(/\D/g, "");
    return digits === "" ? number : `${digits}@s.whatsapp.net`;
}

async function readBody(request: IncomingMessage): Promise<string> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk as Uint8Array));
    }
    return Buffer.concat(chunks).toString("utf8");
}

function parseBody(text: string): Record<string, unknown> {
    if (text.trim() === "") {
        return {};
    }
    try {
        return asRecord(JSON.parse(text));
    } catch {
        return {};
    }
}

function sendJson(response: ServerResponse, status: number, value: unknown): void {
    const body = JSON.stringify(value);
    response.writeHead(status, { "content-type": "application/json" });
    response.end(body);
}

export async function startEvolutionSink(): Promise<EvolutionSink> {
    const apiKey = `e2e-evolution-${randomBytes(16).toString("hex")}`;
    const instances = new Map<string, InstanceState>();
    let counter = 0;

    function nextId(): string {
        counter += 1;
        return `EVO-E2E-${counter}`;
    }

    function ensureInstance(name: string): InstanceState {
        const existing = instances.get(name);
        if (existing) {
            return existing;
        }
        const created: InstanceState = {
            name,
            state: "connecting",
            outbound: [],
            reactions: [],
            mediaByMessageId: new Map(),
        };
        instances.set(name, created);
        return created;
    }

    function recordOutbound(
        state: InstanceState,
        kind: string,
        body: Record<string, unknown>,
        fields: Partial<OutboundRecord> = {},
    ): OutboundRecord {
        const record: OutboundRecord = {
            kind,
            instance: state.name,
            body,
            receivedAt: new Date().toISOString(),
            ...fields,
        };
        state.outbound.push(record);
        return record;
    }

    function sentKey(body: Record<string, unknown>): Record<string, unknown> {
        return {
            id: nextId(),
            remoteJid: jidForNumber(asString(body.number)),
            fromMe: true,
        };
    }

    async function handle(request: IncomingMessage, response: ServerResponse): Promise<void> {
        const parsedUrl = new URL(request.url ?? "/", "http://127.0.0.1");
        const segments = parsedUrl.pathname
            .split("/")
            .filter((segment) => segment !== "")
            .map((segment) => decodeURIComponent(segment));
        const method = request.method ?? "GET";
        const body = parseBody(await readBody(request));

        if (
            segments[0] === "__e2e" &&
            segments[1] === "evolution" &&
            segments[3] === "open" &&
            method === "POST"
        ) {
            ensureInstance(segments[2] ?? "").state = "open";
            sendJson(response, 200, { instance: segments[2] ?? "", state: "open" });
            return;
        }

        if (request.headers.apikey !== apiKey) {
            sendJson(response, 401, { error: "unauthorized", message: "invalid apikey" });
            return;
        }

        const [section, action, target] = segments;

        if (section === "instance" && action === "create" && method === "POST") {
            const name = asString(body.instanceName) || "instance";
            const state = ensureInstance(name);
            sendJson(response, 200, {
                instance: { instanceName: name, state: state.state },
            });
            return;
        }

        if (section === "instance" && action === "connect" && method === "GET" && target) {
            ensureInstance(target);
            sendJson(response, 200, {
                count: 1,
                code: QR_TEXT,
                base64: QR_BASE64,
                qrcode: { base64: QR_BASE64, code: QR_TEXT, count: 1 },
            });
            return;
        }

        if (section === "instance" && action === "connectionState" && method === "GET" && target) {
            const state = ensureInstance(target);
            sendJson(response, 200, {
                instance: { instanceName: target, state: state.state },
                state: state.state,
            });
            return;
        }

        if (section === "instance" && action === "fetchInstances" && method === "GET") {
            sendJson(
                response,
                200,
                [...instances.values()].map((state) => ({
                    instance: {
                        instanceName: state.name,
                        ownerJid: OWNER_JID,
                        connectionState: state.state,
                    },
                    ownerJid: OWNER_JID,
                    connectionState: state.state,
                })),
            );
            return;
        }

        if (section === "instance" && action === "logout" && method === "DELETE" && target) {
            const state = instances.get(target);
            if (state) {
                state.state = "close";
            }
            sendJson(response, 200, { success: true });
            return;
        }

        if (section === "instance" && action === "delete" && method === "DELETE" && target) {
            instances.delete(target);
            sendJson(response, 200, { success: true });
            return;
        }

        if (section === "settings" && action === "set" && method === "POST" && target) {
            ensureInstance(target).settings = body;
            sendJson(response, 200, body);
            return;
        }

        if (section === "webhook" && action === "set" && method === "POST" && target) {
            const webhook = asRecord(body.webhook);
            const rawHeaders = asRecord(webhook.headers);
            const headers: Record<string, string> = {};
            for (const [name, value] of Object.entries(rawHeaders)) {
                headers[name] = asString(value);
            }
            const events = Array.isArray(webhook.events)
                ? webhook.events.filter((event): event is string => typeof event === "string")
                : [];
            ensureInstance(target).webhook = {
                url: asString(webhook.url),
                headers,
                events,
            };
            sendJson(response, 200, { success: true });
            return;
        }

        if (section === "message" && action === "sendText" && method === "POST" && target) {
            const state = ensureInstance(target);
            recordOutbound(state, "sendText", body, {
                number: asString(body.number),
                text: asString(body.text),
            });
            sendJson(response, 200, { key: sentKey(body), messageTimestamp: nowSeconds() });
            return;
        }

        if (section === "message" && action === "sendMedia" && method === "POST" && target) {
            const state = ensureInstance(target);
            recordOutbound(state, "sendMedia", body, {
                number: asString(body.number),
                mediatype: asString(body.mediatype),
                mimetype: asString(body.mimetype),
                fileName: asString(body.fileName),
                caption: asString(body.caption),
            });
            sendJson(response, 200, { key: sentKey(body), messageTimestamp: nowSeconds() });
            return;
        }

        if (section === "message" && action === "sendReaction" && method === "POST" && target) {
            const state = ensureInstance(target);
            const key = asRecord(body.key);
            recordOutbound(state, "sendReaction", body, {
                reaction: asString(body.reaction),
                key,
            });
            sendJson(response, 200, {
                key: {
                    id: nextId(),
                    remoteJid: asString(key.remoteJid),
                    fromMe: true,
                },
                messageTimestamp: nowSeconds(),
            });
            return;
        }

        if (section === "chat" && action === "findMessages" && method === "POST" && target) {
            const state = ensureInstance(target);
            const where = asRecord(body.where);
            const wantedKey = asRecord(where.key);
            const wantedJid = asString(wantedKey.remoteJid) || asString(wantedKey.remoteJidAlt);
            const window = asRecord(where.messageTimestamp);
            const since = typeof window.gte === "number" ? window.gte : undefined;
            const until = typeof window.lte === "number" ? window.lte : undefined;
            const records = state.reactions.filter((record) => {
                const key = asRecord(record.key);
                if (wantedJid !== "" && asString(key.remoteJid) !== wantedJid) {
                    return false;
                }
                const timestamp = typeof record.messageTimestamp === "number" ? record.messageTimestamp : 0;
                const timestampMs = timestamp * 1000;
                if (since !== undefined && timestampMs < since) {
                    return false;
                }
                if (until !== undefined && timestampMs > until) {
                    return false;
                }
                return true;
            });
            sendJson(response, 200, {
                messages: { records, total: records.length },
                count: records.length,
            });
            return;
        }

        if (section === "chat" && action === "findContacts" && method === "POST" && target) {
            ensureInstance(target);
            const where = asRecord(body.where);
            sendJson(response, 200, [
                { remoteJid: asString(where.remoteJid), profilePicUrl: PROFILE_PICTURE_URL },
            ]);
            return;
        }

        if (section === "chat" && action === "fetchProfilePictureUrl" && method === "POST" && target) {
            ensureInstance(target);
            sendJson(response, 200, { profilePictureUrl: PROFILE_PICTURE_URL });
            return;
        }

        if (section === "chat" && action === "sendPresence" && method === "POST" && target) {
            const state = ensureInstance(target);
            recordOutbound(state, "sendPresence", body, {
                number: asString(body.number),
                presence: asString(body.presence),
            });
            sendJson(response, 200, { success: true });
            return;
        }

        if (section === "chat" && action === "getBase64FromMediaMessage" && method === "POST" && target) {
            const state = ensureInstance(target);
            const message = asRecord(body.message);
            const key = asRecord(message.key);
            const messageId = asString(key.id);
            const content = asRecord(message.message);
            const image = asRecord(content.imageMessage);
            const document = asRecord(content.documentMessage);
            const stored = state.mediaByMessageId.get(messageId);
            const inlineBase64 = asString(image.base64) || asString(document.base64);
            const base64 = stored?.base64 ?? (inlineBase64 !== "" ? inlineBase64 : QR_BASE64);
            const mimetype =
                stored?.mimetype ||
                asString(image.mimetype) ||
                asString(document.mimetype) ||
                "application/octet-stream";
            const fileName = stored?.fileName || asString(image.fileName) || asString(document.fileName);
            sendJson(response, 200, {
                data: {
                    base64,
                    mimetype,
                    ...(fileName !== "" ? { fileName } : {}),
                },
            });
            return;
        }

        sendJson(response, 404, { error: "not found", message: "unknown sink route" });
    }

    const server: Server = createServer((request, response) => {
        handle(request, response).catch(() => {
            if (!response.headersSent) {
                sendJson(response, 500, { error: "sink error", message: "sink request failed" });
            } else {
                response.end();
            }
        });
    });

    await new Promise<void>((resolve) => {
        server.listen(0, "127.0.0.1", resolve);
    });
    const address = server.address();
    const port = address !== null && typeof address === "object" ? address.port : 0;
    const url = `http://127.0.0.1:${port}`;

    async function postInbound(instance: string, envelope: Record<string, unknown>): Promise<void> {
        const state = ensureInstance(instance);
        const capture = state.webhook;
        if (!capture || capture.url === "") {
            throw new Error(`no webhook captured for instance ${instance}`);
        }
        const delivery = await fetch(capture.url, {
            method: "POST",
            headers: { "content-type": "application/json", ...capture.headers },
            body: JSON.stringify(envelope),
        });
        if (!delivery.ok) {
            throw new Error(`webhook delivery for instance ${instance} answered ${delivery.status}`);
        }
    }

    function baseKey(options: InboundBase): Record<string, unknown> {
        const key: Record<string, unknown> = {
            id: options.id ?? nextId(),
            remoteJid: options.jid ?? DEFAULT_JID,
            fromMe: options.fromMe ?? false,
        };
        if (options.participant) {
            key.participant = options.participant;
        }
        if (options.participantAlt) {
            key.participantAlt = options.participantAlt;
        }
        return key;
    }

    function envelope(
        instance: string,
        options: InboundBase,
        messageType: string,
        message: Record<string, unknown>,
        timestampSeconds?: number,
    ): Record<string, unknown> {
        const data: Record<string, unknown> = {
            key: baseKey(options),
            messageType,
            message,
            messageTimestamp: timestampSeconds ?? options.timestampSeconds ?? nowSeconds(),
        };
        if (options.pushName) {
            data.pushName = options.pushName;
        }
        return { event: "messages.upsert", instance, data };
    }

    function resolveMediaBase64(options: InboundMediaOptions, fallback: string): string {
        if (options.bytes) {
            return Buffer.from(options.bytes).toString("base64");
        }
        if (options.base64) {
            return options.base64.startsWith("data:")
                ? (options.base64.split(",")[1] ?? fallback)
                : options.base64;
        }
        return fallback;
    }

    async function inboundText(instance: string, options: InboundTextOptions): Promise<void> {
        const built = envelope(instance, options, "conversation", {
            conversation: options.text,
        });
        await postInbound(instance, built);
    }

    async function inboundImage(
        instance: string,
        input: InboundMediaOptions = {},
    ): Promise<void> {
        const state = ensureInstance(instance);
        const options: InboundMediaOptions = { ...input, id: input.id ?? nextId() };
        const mimetype = options.mimetype ?? "image/jpeg";
        const base64 = resolveMediaBase64(options, QR_BASE64);
        const key = baseKey(options);
        const imageMessage: Record<string, unknown> = {
            mimetype,
            width: options.width ?? 1,
            height: options.height ?? 1,
            directPath: "/e2e/media",
            mediaKey: Buffer.from("e2e-media-key").toString("base64"),
            url: options.url ?? "https://e2e.invalid/media",
        };
        if (options.caption !== undefined) {
            imageMessage.caption = options.caption;
        }
        if (options.fileName !== undefined) {
            imageMessage.fileName = options.fileName;
        }
        state.mediaByMessageId.set(asString(key.id), {
            base64,
            mimetype,
            fileName: options.fileName,
        });
        await postInbound(instance, envelope(instance, options, "imageMessage", { imageMessage }));
    }

    async function inboundDocument(
        instance: string,
        input: InboundMediaOptions = {},
    ): Promise<void> {
        const state = ensureInstance(instance);
        const options: InboundMediaOptions = { ...input, id: input.id ?? nextId() };
        const mimetype = options.mimetype ?? "application/pdf";
        const fileName = options.fileName ?? "document.pdf";
        const base64 = resolveMediaBase64(options, DOCUMENT_BASE64);
        const key = baseKey(options);
        const documentMessage: Record<string, unknown> = {
            mimetype,
            fileName,
            directPath: "/e2e/media",
            mediaKey: Buffer.from("e2e-media-key").toString("base64"),
            url: options.url ?? "https://e2e.invalid/media",
        };
        if (options.caption !== undefined) {
            documentMessage.caption = options.caption;
        }
        state.mediaByMessageId.set(asString(key.id), { base64, mimetype, fileName });
        await postInbound(
            instance,
            envelope(instance, options, "documentMessage", { documentMessage }),
        );
    }

    async function inboundReaction(
        instance: string,
        options: InboundReactionOptions,
    ): Promise<void> {
        const state = ensureInstance(instance);
        const senderTimestampMs = options.senderTimestampMs ?? Date.now();
        const jid = options.jid ?? DEFAULT_JID;
        const innerKey: Record<string, unknown> = {
            id: options.targetId,
            remoteJid: jid,
            fromMe: options.targetFromMe ?? false,
        };
        const built = envelope(
            instance,
            options,
            "reactionMessage",
            {
                reactionMessage: {
                    key: innerKey,
                    text: options.emoji ?? options.text ?? "",
                    senderTimestampMs,
                },
            },
            Math.floor(senderTimestampMs / 1000),
        );
        state.reactions.push(asRecord(built.data));
        await postInbound(instance, built);
    }

    async function open(instance: string): Promise<void> {
        ensureInstance(instance).state = "open";
    }

    async function webhook(instance: string): Promise<WebhookCapture> {
        const capture = instances.get(instance)?.webhook;
        if (!capture) {
            return { url: "", headers: {} };
        }
        return { url: capture.url, headers: { ...capture.headers } };
    }

    async function outbound(instance: string): Promise<OutboundRecord[]> {
        const state = instances.get(instance);
        return state ? state.outbound.map((record) => ({ ...record })) : [];
    }

    async function stop(): Promise<void> {
        await new Promise<void>((resolve) => {
            server.close(() => resolve());
            server.closeAllConnections();
        });
    }

    return {
        url,
        apiKey,
        open,
        webhook,
        outbound,
        inbound: {
            text: inboundText,
            image: inboundImage,
            document: inboundDocument,
            reaction: inboundReaction,
        },
        stop,
    };
}
