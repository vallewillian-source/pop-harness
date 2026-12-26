import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { randomBytes } from "node:crypto";
import { deflateSync } from "node:zlib";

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
    seconds?: number;
    voice?: boolean;
    forwarded?: boolean;
    fileLength?: number;
};

export type InboundReactionOptions = InboundBase & {
    targetId: string;
    targetFromMe?: boolean;
    emoji?: string;
    text?: string;
    senderTimestampMs?: number;
};

export type SinkContact = {
    id?: string;
    remoteJid?: string;
    lid?: string;
    name?: string;
    notify?: string;
    pushName?: string;
    statusText?: string;
    business?: Record<string, unknown>;
};

export type EvolutionSink = {
    url: string;
    apiKey: string;
    open(instance: string): Promise<void>;
    webhook(instance: string): Promise<WebhookCapture>;
    outbound(instance: string): Promise<OutboundRecord[]>;
    setContacts?(instance: string, contacts: SinkContact[]): Promise<void>;
    contactsUpsert?(instance: string, contacts: SinkContact[]): Promise<void>;
    inbound: {
        text(instance: string, options: InboundTextOptions): Promise<void>;
        image(instance: string, options?: InboundMediaOptions): Promise<void>;
        document(instance: string, options?: InboundMediaOptions): Promise<void>;
        audio(instance: string, options?: InboundMediaOptions): Promise<void>;
        video(instance: string, options?: InboundMediaOptions): Promise<void>;
        sticker(instance: string, options?: InboundMediaOptions): Promise<void>;
        reaction(instance: string, options: InboundReactionOptions): Promise<void>;
    };
    connectionUpdate?(instance: string, state: string): Promise<void>;
    setOwnerNumber?(instance: string, number: string): Promise<void>;
    setProfilePicture?(contact: string, url: string | null): Promise<void>;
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
    ownerJid: string;
    webhook?: WebhookCapture & { events: string[] };
    settings?: Record<string, unknown>;
    outbound: OutboundRecord[];
    reactions: Record<string, unknown>[];
    mediaByMessageId: Map<string, { base64: string; mimetype: string; fileName?: string }>;
    contacts: SinkContact[];
    unknownNumbers: Set<string>;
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
        const fields: Record<string, unknown> = {};
        for (const key of ["number", "mediatype", "mimetype", "fileName", "caption", "media", "file"]) {
            const match = new RegExp(`name="${key}"\\r\\n\\r\\n([^\\r\\n]*)`).exec(text);
            if (match !== null && match[1] !== undefined && !key.includes("file")) {
                fields[key] = match[1];
            }
        }
        const fileMatch = /name="(?:media|file)"; filename="([^"]+)"/.exec(text);
        if (fileMatch !== null && fileMatch[1] !== undefined) {
            fields.fileName = fileMatch[1];
        }
        return fields;
    }
}

function sendJson(response: ServerResponse, status: number, value: unknown): void {
    const body = JSON.stringify(value);
    response.writeHead(status, { "content-type": "application/json" });
    response.end(body);
}

const CRC_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let index = 0; index < 256; index += 1) {
        let value = index;
        for (let bit = 0; bit < 8; bit += 1) {
            value = (value & 1) === 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
        }
        table[index] = value >>> 0;
    }
    return table;
})();

function crc32(bytes: Uint8Array): number {
    let crc = 0xffffffff;
    for (const byte of bytes) {
        crc = (CRC_TABLE[(crc ^ byte) & 0xff] ?? 0) ^ (crc >>> 8);
    }
    return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Buffer): Buffer {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length, 0);
    const typeBytes = Buffer.from(type, "ascii");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([typeBytes, data])), 0);
    return Buffer.concat([length, typeBytes, data, crc]);
}

function profilePicturePng(name: string): Buffer {
    const width = 8;
    const height = 8;
    let hash = 2166136261;
    for (const character of name) {
        hash ^= character.charCodeAt(0);
        hash = Math.imul(hash, 16777619) >>> 0;
    }
    const red = hash & 0xff;
    const green = (hash >>> 8) & 0xff;
    const blue = (hash >>> 16) & 0xff;
    const raw = Buffer.alloc((width * 3 + 1) * height);
    for (let y = 0; y < height; y += 1) {
        const row = y * (width * 3 + 1);
        raw[row] = 0;
        for (let x = 0; x < width; x += 1) {
            const offset = row + 1 + x * 3;
            raw[offset] = red;
            raw[offset + 1] = green;
            raw[offset + 2] = blue;
        }
    }
    const header = Buffer.alloc(13);
    header.writeUInt32BE(width, 0);
    header.writeUInt32BE(height, 4);
    header[8] = 8;
    header[9] = 2;
    header[10] = 0;
    header[11] = 0;
    header[12] = 0;
    const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    return Buffer.concat([
        signature,
        pngChunk("IHDR", header),
        pngChunk("IDAT", deflateSync(raw)),
        pngChunk("IEND", Buffer.alloc(0)),
    ]);
}

function pictureKeys(contact: string): string[] {
    const raw = contact.trim();
    if (raw === "") {
        return [];
    }
    const keys = [raw.toLowerCase()];
    const phoneLike = raw.includes("@") || /^[0-9+() .-]+$/.test(raw);
    if (phoneLike) {
        const digits = raw.includes("@")
            ? ((raw.split("@")[0] ?? "").split(":")[0] ?? "").replace(/\D/g, "")
            : raw.replace(/\D/g, "");
        if (digits !== "") {
            keys.push(digits, `${digits}@s.whatsapp.net`);
        }
    }
    return [...new Set(keys)];
}

export async function startEvolutionSink(): Promise<EvolutionSink> {
    const apiKey = `e2e-evolution-${randomBytes(16).toString("hex")}`;
    const instances = new Map<string, InstanceState>();
    const profilePictures = new Map<string, string | null>();
    const renderedPictures = new Map<string, Buffer>();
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
            ownerJid: OWNER_JID,
            outbound: [],
            reactions: [],
            mediaByMessageId: new Map(),
            contacts: [],
            unknownNumbers: new Set(),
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

        if (
            segments[0] === "__e2e" &&
            segments[1] === "evolution" &&
            segments[2] === "picture" &&
            method === "GET"
        ) {
            const name = segments.slice(3).join("/") || "default";
            let image = renderedPictures.get(name);
            if (image === undefined) {
                image = profilePicturePng(name);
                renderedPictures.set(name, image);
            }
            response.writeHead(200, {
                "content-type": "image/png",
                "content-length": String(image.length),
                "cache-control": "no-store",
            });
            response.end(image);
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
                        ownerJid: state.ownerJid,
                        connectionState: state.state,
                    },
                    ownerJid: state.ownerJid,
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

        if (section === "chat" && action === "checkNumberStatus" && method === "POST" && target) {
            const state = ensureInstance(target);
            const numbers = Array.isArray(body.numbers) ? body.numbers : [];
            sendJson(
                response,
                200,
                numbers.map((value) => {
                    const digits = asString(value).replace(/\D/g, "");
                    const exists = digits !== "" && !state.unknownNumbers.has(digits);
                    return exists
                        ? { exists: true, number: digits, jid: `${digits}@s.whatsapp.net` }
                        : { exists: false, number: digits };
                }),
            );
            return;
        }

        if (
            (section === "chat" &&
                (action === "fetchProfileStatus" || action === "fetchBusinessProfile") &&
                method === "POST" &&
                target)
        ) {
            const state = ensureInstance(target);
            const wanted = asString(body.number).replace(/\D/g, "");
            const contact = state.contacts.find((candidate) => {
                const jid = candidate.remoteJid ?? candidate.id ?? "";
                return jid.replace(/\D/g, "") === wanted && wanted !== "";
            });
            if (action === "fetchProfileStatus") {
                sendJson(response, 200, {
                    ...(contact?.statusText !== undefined ? { status: contact.statusText } : {}),
                });
            } else {
                sendJson(response, 200, contact?.business ?? {});
            }
            return;
        }

        if (section === "chat" && action === "findContacts" && method === "POST" && target) {
            const state = ensureInstance(target);
            const where = asRecord(body.where);
            const remoteJid = asString(where.remoteJid);
            if (remoteJid === "") {
                sendJson(response, 200, state.contacts);
                return;
            }
            const configured = pictureOf(remoteJid);
            if (configured === null) {
                sendJson(response, 200, [{ remoteJid }]);
                return;
            }
            sendJson(response, 200, [
                { remoteJid, profilePicUrl: configured ?? PROFILE_PICTURE_URL },
            ]);
            return;
        }

        if (section === "chat" && action === "fetchProfilePictureUrl" && method === "POST" && target) {
            ensureInstance(target);
            const configured = pictureOf(asString(body.number));
            if (configured === null) {
                sendJson(response, 200, {});
                return;
            }
            sendJson(response, 200, {
                profilePictureUrl: configured ?? PROFILE_PICTURE_URL,
            });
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
            const audio = asRecord(content.audioMessage);
            const video = asRecord(content.videoMessage);
            const sticker = asRecord(content.stickerMessage);
            const mediaContent = [image, document, audio, video, sticker].find(
                (candidate) => Object.keys(candidate).length > 0,
            ) ?? {};
            const stored = state.mediaByMessageId.get(messageId);
            const inlineBase64 = asString(mediaContent.base64);
            const base64 = stored?.base64 ?? (inlineBase64 !== "" ? inlineBase64 : QR_BASE64);
            const mimetype =
                stored?.mimetype || asString(mediaContent.mimetype) || "application/octet-stream";
            const fileName = stored?.fileName || asString(mediaContent.fileName);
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
        if (options.fileLength !== undefined) {
            imageMessage.fileLength = options.fileLength;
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
        if (options.fileLength !== undefined) {
            documentMessage.fileLength = options.fileLength;
        }
        state.mediaByMessageId.set(asString(key.id), { base64, mimetype, fileName });
        await postInbound(
            instance,
            envelope(instance, options, "documentMessage", { documentMessage }),
        );
    }

    async function inboundTypedMedia(
        instance: string,
        input: InboundMediaOptions,
        messageKey: string,
        defaultMimetype: string,
        defaultFileName: string,
    ): Promise<void> {
        const state = ensureInstance(instance);
        const options: InboundMediaOptions = { ...input, id: input.id ?? nextId() };
        const mimetype = options.mimetype ?? defaultMimetype;
        const fileName = options.fileName ?? defaultFileName;
        const base64 = resolveMediaBase64(options, QR_BASE64);
        const key = baseKey(options);
        const media: Record<string, unknown> = {
            mimetype,
            fileName,
            directPath: "/e2e/media",
            mediaKey: Buffer.from("e2e-media-key").toString("base64"),
            url: options.url ?? "https://e2e.invalid/media",
        };
        if (options.caption !== undefined) {
            media.caption = options.caption;
        }
        if (options.seconds !== undefined) {
            media.seconds = options.seconds;
        }
        if (options.voice !== undefined) {
            media.ptt = options.voice;
        }
        if (options.forwarded === true) {
            media.contextInfo = { isForwarded: true, forwardingScore: 1 };
        }
        media.fileLength = options.fileLength ?? Buffer.from(base64, "base64").length;
        state.mediaByMessageId.set(asString(key.id), { base64, mimetype, fileName });
        await postInbound(instance, envelope(instance, options, messageKey, { [messageKey]: media }));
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

    function pictureOf(contact: string): string | null | undefined {
        for (const key of pictureKeys(contact)) {
            if (profilePictures.has(key)) {
                return profilePictures.get(key) ?? null;
            }
        }
        return undefined;
    }

    async function setContacts(instance: string, contacts: SinkContact[]): Promise<void> {
        ensureInstance(instance).contacts = contacts.map((contact) => ({ ...contact }));
    }

    async function contactsUpsert(instance: string, contacts: SinkContact[]): Promise<void> {
        const state = ensureInstance(instance);
        for (const item of contacts) {
            const key = item.remoteJid ?? item.id ?? "";
            const index = state.contacts.findIndex(
                (candidate) => (candidate.remoteJid ?? candidate.id ?? "") === key && key !== "",
            );
            if (index >= 0) {
                state.contacts[index] = { ...state.contacts[index], ...item };
            } else {
                state.contacts.push({ ...item });
            }
        }
        await postInbound(instance, {
            event: "contacts.upsert",
            instance,
            data: contacts,
        });
    }

    async function open(instance: string): Promise<void> {
        const created = ensureInstance(instance);
        created.state = "open";
        if (created.webhook !== undefined && created.webhook.url !== "") {
            await postInbound(instance, {
                event: "connection.update",
                instance,
                data: { state: "open" },
            });
        }
    }

    async function connectionUpdate(instance: string, state: string): Promise<void> {
        const created = ensureInstance(instance);
        const lowered = state.trim().toLowerCase();
        if (lowered === "open" || lowered === "connected") {
            created.state = "open";
        } else if (lowered === "close" || lowered === "closed" || lowered === "disconnected") {
            created.state = "close";
        } else if (lowered === "connecting") {
            created.state = "connecting";
        }
        await postInbound(instance, {
            event: "connection.update",
            instance,
            data: { state },
        });
    }

    async function setOwnerNumber(instance: string, number: string): Promise<void> {
        const trimmed = number.trim();
        if (trimmed === "") {
            throw new Error("owner number cannot be empty");
        }
        ensureInstance(instance).ownerJid = jidForNumber(trimmed);
    }

    async function setProfilePicture(contact: string, url: string | null): Promise<void> {
        const keys = pictureKeys(contact);
        if (keys.length === 0) {
            throw new Error("profile picture needs a contact");
        }
        const stored = url === null || url.trim() === "" ? null : url.trim();
        for (const key of keys) {
            profilePictures.set(key, stored);
        }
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
            audio: (instance, options = {}) =>
                inboundTypedMedia(instance, options, "audioMessage", "audio/ogg", "audio.ogg"),
            video: (instance, options = {}) =>
                inboundTypedMedia(instance, options, "videoMessage", "video/mp4", "video.mp4"),
            sticker: (instance, options = {}) =>
                inboundTypedMedia(instance, options, "stickerMessage", "image/webp", "sticker.webp"),
            reaction: inboundReaction,
        },
        connectionUpdate,
        setOwnerNumber,
        setProfilePicture,
        setContacts,
        contactsUpsert,
        stop,
    };
}
