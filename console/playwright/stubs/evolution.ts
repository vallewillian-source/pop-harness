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
    formFields?: Record<string, string>;
    quoted?: Record<string, unknown> | null;
    quoteApplied?: boolean;
    status?: number;
    reason?: string;
    receivedAt: string;
};

export type SendFailureRule = {
    kind?: "sendText" | "sendMedia";
    status?: number;
    textIncludes?: string;
    captionIncludes?: string;
    fileNameIncludes?: string;
    times?: number;
    delayMs?: number;
};

export type NumberCheckFailureRule = {
    status?: number;
    times?: number;
    delayMs?: number;
};

export type InboundReplyQuote = {
    stanzaId: string;
    participant?: string;
    participantAlt?: string;
    remoteJid?: string;
    remoteJidAlt?: string;
    fromMe?: boolean;
    quotedMessage?: Record<string, unknown>;
    placement?: "data" | "inner" | "ephemeral" | "documentWithCaption";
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
    reply?: InboundReplyQuote;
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
    setUnknownNumbers?(instance: string, numbers: string[]): Promise<void>;
    failNumberCheck?(instance: string, rule: NumberCheckFailureRule): Promise<void>;
    clearNumberCheckFailures?(instance: string): Promise<void>;
    failSend(instance: string, rule: SendFailureRule): Promise<void>;
    clearFailures(instance: string): Promise<void>;
    rejected(instance: string): Promise<OutboundRecord[]>;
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
    rejectedOutbound: OutboundRecord[];
    failures: SendFailureRule[];
    reactions: Record<string, unknown>[];
    mediaByMessageId: Map<string, { base64: string; mimetype: string; fileName?: string }>;
    contacts: SinkContact[];
    unknownNumbers: Set<string>;
    checkFailures: NumberCheckFailureRule[];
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

function jidDigits(jid: string): string {
    const local = jid.split("@")[0] ?? "";
    return (local.split(":")[0] ?? "").replace(/\D/g, "");
}

function whatsappJidForNumber(number: string): string {
    const raw = number.trim();
    if (raw.includes("@")) {
        return raw;
    }
    const digits = raw.replace(/\D/g, "");
    if (digits.startsWith("55") && digits.length === 12) {
        return `${digits.slice(0, 4)}9${digits.slice(4)}@s.whatsapp.net`;
    }
    return digits === "" ? raw : `${digits}@s.whatsapp.net`;
}

async function readBody(request: IncomingMessage): Promise<string> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk as Uint8Array));
    }
    return Buffer.concat(chunks).toString("utf8");
}

type MultipartFile = {
    name: string;
    filename: string;
    mime: string;
    size: number;
};

type ParsedRequest = {
    body: Record<string, unknown>;
    formFields?: Record<string, string>;
    file?: MultipartFile;
    rawText: string;
};

function multipartBoundary(contentType: string): string {
    const match = /boundary=(?:"([^"]+)"|([^;]+))/i.exec(contentType);
    if (match === null) {
        return "";
    }
    return (match[1] ?? match[2] ?? "").trim();
}

function parseMultipart(text: string, contentType: string): ParsedRequest {
    const boundary = multipartBoundary(contentType);
    if (boundary === "") {
        return { body: {}, rawText: text };
    }
    const fields: Record<string, string> = {};
    let file: MultipartFile | undefined;
    const chunks = text.split(`--${boundary}`);
    for (const chunk of chunks) {
        if (chunk.startsWith("--")) {
            continue;
        }
        const normalized = chunk.replace(/^\r?\n/, "").replace(/\r?\n$/, "");
        const separator = normalized.indexOf("\r\n\r\n");
        if (separator < 0) {
            continue;
        }
        const headerText = normalized.slice(0, separator);
        const content = normalized.slice(separator + 4);
        const disposition = /content-disposition:\s*form-data;([^\r\n]+)/i.exec(headerText)?.[1] ?? "";
        const name = /name="([^"]+)"/.exec(disposition)?.[1] ?? "";
        const filename = /filename="([^"]+)"/.exec(disposition)?.[1];
        if (name === "") {
            continue;
        }
        if (filename !== undefined) {
            const mime = /content-type:\s*([^\r\n]+)/i.exec(headerText)?.[1]?.trim() || "application/octet-stream";
            file = { name, filename, mime, size: Buffer.byteLength(content, "utf8") };
            continue;
        }
        fields[name] = content;
    }
    const body: Record<string, unknown> = { ...fields };
    if (file !== undefined) {
        body.fileName = file.filename;
    }
    return { body, formFields: fields, file, rawText: text };
}

function parseRequest(rawText: string, contentType: string): ParsedRequest {
    if (rawText.trim() === "") {
        return { body: {}, rawText };
    }
    if (contentType.toLowerCase().startsWith("multipart/form-data")) {
        return parseMultipart(rawText, contentType);
    }
    try {
        return { body: asRecord(JSON.parse(rawText)), rawText };
    } catch {
        return parseMultipart(rawText, contentType);
    }
}

function bracketSegments(name: string): string[] | null {
    const open = name.indexOf("[");
    if (open < 0) {
        return null;
    }
    const segments = [name.slice(0, open)];
    let rest = name.slice(open);
    while (rest.length > 0) {
        if (!rest.startsWith("[")) {
            return null;
        }
        const close = rest.indexOf("]");
        if (close < 0) {
            return null;
        }
        segments.push(rest.slice(1, close));
        rest = rest.slice(close + 1);
    }
    return segments;
}

function insertNested(
    root: Record<string, unknown>,
    head: string,
    tail: string[],
    value: string,
): void {
    if (tail.length === 0) {
        root[head] = value;
        return;
    }
    let entry = root[head];
    if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
        entry = {};
        root[head] = entry;
    }
    insertNested(entry as Record<string, unknown>, tail[0] ?? "", tail.slice(1), value);
}

function nestedQuoted(fields: Record<string, string>): Record<string, unknown> {
    const root: Record<string, unknown> = {};
    for (const [name, value] of Object.entries(fields)) {
        const segments = bracketSegments(name);
        if (segments === null || segments[0] !== "quoted" || segments.length < 3) {
            continue;
        }
        const rest = segments.slice(1);
        insertNested(root, rest[0] ?? "", rest.slice(1), value);
    }
    return root;
}

type QuoteCheck = {
    status: number;
    reason: string;
    quoted: Record<string, unknown> | null;
};

function checkJsonQuoted(body: Record<string, unknown>): QuoteCheck {
    if (!("quoted" in body)) {
        return { status: 200, reason: "", quoted: null };
    }
    const quoted = body.quoted;
    if (typeof quoted === "string") {
        return { status: 400, reason: "the quoted field is JSON text", quoted: null };
    }
    if (quoted === null || typeof quoted !== "object" || Array.isArray(quoted)) {
        return { status: 200, reason: "", quoted: null };
    }
    const object = quoted as Record<string, unknown>;
    const key = asRecord(object.key);
    if ("fromMe" in object || (object.key !== undefined && "fromMe" in key)) {
        return { status: 400, reason: "the quoted key carries fromMe", quoted: null };
    }
    if (object.key === null || typeof object.key !== "object" || Array.isArray(object.key)) {
        return { status: 200, reason: "", quoted: null };
    }
    const hasId = typeof key.id === "string" && key.id !== "";
    const completeKey =
        hasId && typeof key.remoteJid === "string" && typeof key.participant === "string";
    const message = object.message;
    const hasMessage =
        message !== null &&
        typeof message === "object" &&
        !Array.isArray(message) &&
        Object.keys(message as Record<string, unknown>).length > 0;
    if (completeKey && hasMessage) {
        return { status: 200, reason: "", quoted: structuredClone(object) };
    }
    if (hasId) {
        return { status: 200, reason: "", quoted: null };
    }
    return { status: 400, reason: "the quoted key has no id", quoted: null };
}

function checkMultipartQuoted(fields: Record<string, string>): QuoteCheck {
    const entries = Object.entries(fields);
    if (entries.some(([name, value]) => name === "quoted" && value.trimStart().startsWith("{"))) {
        return { status: 500, reason: "the quoted field is JSON text in a multipart body", quoted: null };
    }
    if (entries.some(([name]) => name === "fromMe" || name === "quoted[fromMe]" || name === "quoted[key][fromMe]")) {
        return { status: 400, reason: "fromMe is not accepted as a field", quoted: null };
    }
    if (!entries.some(([name]) => name.startsWith("quoted["))) {
        return { status: 200, reason: "", quoted: null };
    }
    const names = new Set(entries.map(([name]) => name));
    if (!names.has("quoted[key][id]")) {
        return { status: 400, reason: "the quoted key has no id", quoted: null };
    }
    const hasRemote = names.has("quoted[key][remoteJid]");
    const hasParticipant = names.has("quoted[key][participant]");
    const hasMessage = entries.some(([name]) => name.startsWith("quoted[message]["));
    if (hasRemote && hasParticipant && hasMessage) {
        return { status: 200, reason: "", quoted: nestedQuoted(fields) };
    }
    if (!hasMessage && !hasRemote && !hasParticipant) {
        return { status: 200, reason: "", quoted: null };
    }
    return { status: 400, reason: "the quoted block is incomplete", quoted: null };
}

function checkQuote(request: ParsedRequest): QuoteCheck {
    if (request.formFields !== undefined) {
        return checkMultipartQuoted(request.formFields);
    }
    return checkJsonQuoted(request.body);
}

function delay(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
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
            rejectedOutbound: [],
            failures: [],
            reactions: [],
            mediaByMessageId: new Map(),
            contacts: [],
            unknownNumbers: new Set(),
            checkFailures: [],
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

    function recordRejected(
        state: InstanceState,
        kind: string,
        request: ParsedRequest,
        fields: Partial<OutboundRecord> = {},
    ): OutboundRecord {
        const record: OutboundRecord = {
            kind,
            instance: state.name,
            body: request.body,
            formFields: request.formFields === undefined ? undefined : { ...request.formFields },
            receivedAt: new Date().toISOString(),
            ...fields,
        };
        state.rejectedOutbound.push(record);
        return record;
    }

    function nextCheckFailure(state: InstanceState): NumberCheckFailureRule | null {
        for (const rule of state.checkFailures) {
            if (rule.times !== undefined) {
                if (rule.times <= 0) {
                    continue;
                }
                rule.times -= 1;
            }
            return rule;
        }
        return null;
    }

    function nextFailure(state: InstanceState, kind: string, request: ParsedRequest): SendFailureRule | null {
        const body = request.body;
        const text = asString(body.text);
        const caption = asString(body.caption);
        const fileName = asString(body.fileName) || (request.file?.filename ?? "");
        for (const rule of state.failures) {
            if (rule.kind !== undefined && rule.kind !== kind) {
                continue;
            }
            if (rule.textIncludes !== undefined && !text.includes(rule.textIncludes)) {
                continue;
            }
            if (rule.captionIncludes !== undefined && !caption.includes(rule.captionIncludes)) {
                continue;
            }
            if (rule.fileNameIncludes !== undefined && !fileName.includes(rule.fileNameIncludes)) {
                continue;
            }
            if (rule.times !== undefined) {
                if (rule.times <= 0) {
                    continue;
                }
                rule.times -= 1;
            }
            return rule;
        }
        return null;
    }

    function sentKey(body: Record<string, unknown>): Record<string, unknown> {
        return {
            id: nextId(),
            remoteJid: jidForNumber(asString(body.number)),
            fromMe: true,
        };
    }

    async function answerSend(
        state: InstanceState,
        response: ServerResponse,
        kind: string,
        parsedRequest: ParsedRequest,
        fields: Partial<OutboundRecord>,
    ): Promise<void> {
        const quoteCheck = checkQuote(parsedRequest);
        if (quoteCheck.status >= 400) {
            recordRejected(state, kind, parsedRequest, {
                ...fields,
                quoted: null,
                quoteApplied: false,
                status: quoteCheck.status,
                reason: quoteCheck.reason,
            });
            sendJson(response, quoteCheck.status, { message: quoteCheck.reason });
            return;
        }
        const failure = nextFailure(state, kind, parsedRequest);
        if (failure !== null) {
            if (failure.delayMs !== undefined && failure.delayMs > 0) {
                await delay(failure.delayMs);
            }
            const status = failure.status ?? 500;
            recordRejected(state, kind, parsedRequest, {
                ...fields,
                quoted: quoteCheck.quoted,
                quoteApplied: quoteCheck.quoted !== null,
                status,
                reason: "simulated failure",
            });
            sendJson(response, status, { message: "simulated failure" });
            return;
        }
        const key = sentKey(parsedRequest.body);
        recordOutbound(state, kind, parsedRequest.body, {
            ...fields,
            key,
            formFields: parsedRequest.formFields,
            quoted: quoteCheck.quoted,
            quoteApplied: quoteCheck.quoted !== null,
            status: 200,
        });
        sendJson(response, 200, {
            key,
            messageTimestamp: nowSeconds(),
        });
    }

    async function handle(request: IncomingMessage, response: ServerResponse): Promise<void> {
        const parsedUrl = new URL(request.url ?? "/", "http://127.0.0.1");
        const segments = parsedUrl.pathname
            .split("/")
            .filter((segment) => segment !== "")
            .map((segment) => decodeURIComponent(segment));
        const method = request.method ?? "GET";
        const rawText = await readBody(request);
        const contentType = asString(request.headers["content-type"]);
        const parsedRequest = parseRequest(rawText, contentType);
        const body = parsedRequest.body;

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
            await answerSend(state, response, "sendText", parsedRequest, {
                number: asString(body.number),
                text: asString(body.text),
            });
            return;
        }

        if (section === "message" && action === "sendMedia" && method === "POST" && target) {
            const state = ensureInstance(target);
            await answerSend(state, response, "sendMedia", parsedRequest, {
                number: asString(body.number),
                mediatype: asString(body.mediatype),
                mimetype: asString(body.mimetype),
                fileName: asString(body.fileName),
                caption: asString(body.caption),
            });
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

        if (section === "chat" && action === "whatsappNumbers" && method === "POST" && target) {
            const state = ensureInstance(target);
            const failure = nextCheckFailure(state);
            if (failure !== null) {
                if (failure.delayMs !== undefined && failure.delayMs > 0) {
                    await delay(failure.delayMs);
                }
                const status = failure.status ?? 500;
                sendJson(response, status, { status, error: "simulated check failure", message: [] });
                return;
            }
            const numbers = Array.isArray(body.numbers) ? body.numbers : [];
            sendJson(
                response,
                200,
                numbers.map((value) => {
                    const raw = asString(value);
                    const digits = raw.replace(/\D/g, "");
                    const jid = whatsappJidForNumber(raw);
                    if (raw.includes("@lid")) {
                        return { jid: raw, exists: digits !== "", number: raw, lid: "lid" };
                    }
                    const exists =
                        digits !== "" &&
                        !state.unknownNumbers.has(digits) &&
                        !state.unknownNumbers.has(jidDigits(jid));
                    if (!exists) {
                        return { jid, exists: false, number: raw };
                    }
                    const contact = state.contacts.find((candidate) => {
                        const candidateJid = candidate.remoteJid ?? candidate.id ?? "";
                        return candidateJid !== "" && jidDigits(candidateJid) === jidDigits(jid);
                    });
                    const name = contact?.pushName ?? contact?.name;
                    return {
                        jid,
                        exists: true,
                        number: raw,
                        ...(name !== undefined && name !== "" ? { name } : {}),
                    };
                }),
            );
            return;
        }

        if (section === "chat" && action === "fetchProfile" && method === "POST" && target) {
            const state = ensureInstance(target);
            const raw = asString(body.number).trim();
            const digits = raw.replace(/\D/g, "");
            if (raw === "" || digits === "") {
                sendJson(response, 400, { status: 400, error: "Bad Request", message: [] });
                return;
            }
            const jid = whatsappJidForNumber(raw);
            if (state.unknownNumbers.has(digits) || state.unknownNumbers.has(jidDigits(jid))) {
                sendJson(response, 400, {
                    status: 400,
                    error: "Bad Request",
                    message: [{ jid, exists: false, number: raw }],
                });
                return;
            }
            const contact = state.contacts.find((candidate) => {
                const candidateJid = candidate.remoteJid ?? candidate.id ?? "";
                return (
                    candidateJid === jid ||
                    candidateJid === raw ||
                    (candidateJid !== "" && jidDigits(candidateJid) === jidDigits(jid))
                );
            });
            const business = asRecord(contact?.business);
            const picture = pictureOf(jid) ?? pictureOf(raw);
            const name = contact?.pushName ?? contact?.name;
            const website = business.website;
            const websiteValue = Array.isArray(website) ? website[0] : website;
            sendJson(response, 200, {
                wuid: jid,
                ...(name !== undefined && name !== "" ? { name } : {}),
                numberExists: true,
                picture: picture === undefined ? null : picture,
                status: contact?.statusText ?? null,
                isBusiness:
                    typeof business.isBusiness === "boolean"
                        ? business.isBusiness
                        : Object.keys(business).length > 0,
                ...(business.email !== undefined ? { email: business.email } : {}),
                ...(business.description !== undefined ? { description: business.description } : {}),
                ...(websiteValue !== undefined ? { website: websiteValue } : {}),
            });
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
            const input = asString(body.number);
            const jid = whatsappJidForNumber(input);
            const configured = pictureOf(input);
            if (configured === null) {
                sendJson(response, 200, { wuid: jid, profilePictureUrl: null });
                return;
            }
            sendJson(response, 200, {
                wuid: jid,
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

        if (method === "POST") {
            response.writeHead(404, { "content-type": "text/html; charset=utf-8" });
            response.end(`Cannot POST ${parsedUrl.pathname}`);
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

    function quoteContext(options: InboundBase): Record<string, unknown> | null {
        const reply = options.reply;
        if (reply === undefined) {
            return null;
        }
        const context: Record<string, unknown> = { stanzaId: reply.stanzaId };
        if (reply.participant !== undefined) {
            context.participant = reply.participant;
        }
        if (reply.participantAlt !== undefined) {
            context.participantAlt = reply.participantAlt;
        }
        if (reply.remoteJid !== undefined) {
            context.remoteJid = reply.remoteJid;
        }
        if (reply.remoteJidAlt !== undefined) {
            context.remoteJidAlt = reply.remoteJidAlt;
        }
        if (reply.fromMe !== undefined) {
            context.fromMe = reply.fromMe;
        }
        if (reply.quotedMessage !== undefined) {
            context.quotedMessage = reply.quotedMessage;
        }
        return context;
    }

    function withDataContext(
        built: Record<string, unknown>,
        context: Record<string, unknown> | null,
    ): Record<string, unknown> {
        if (context !== null) {
            asRecord(built.data).contextInfo = context;
        }
        return built;
    }

    async function inboundText(instance: string, options: InboundTextOptions): Promise<void> {
        const context = quoteContext(options);
        const placement = options.reply?.placement ?? "data";
        if (context !== null && placement === "inner") {
            await postInbound(
                instance,
                envelope(instance, options, "extendedTextMessage", {
                    extendedTextMessage: { text: options.text, contextInfo: context },
                }),
            );
            return;
        }
        if (context !== null && placement === "ephemeral") {
            await postInbound(
                instance,
                envelope(instance, options, "ephemeralMessage", {
                    ephemeralMessage: {
                        message: {
                            extendedTextMessage: { text: options.text, contextInfo: context },
                        },
                    },
                }),
            );
            return;
        }
        const built = envelope(instance, options, "conversation", {
            conversation: options.text,
        });
        await postInbound(instance, withDataContext(built, context));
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
        const context = quoteContext(options);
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
        if (context !== null && options.reply?.placement !== "data") {
            imageMessage.contextInfo = context;
        }
        state.mediaByMessageId.set(asString(key.id), {
            base64,
            mimetype,
            fileName: options.fileName,
        });
        const built = envelope(instance, options, "imageMessage", { imageMessage });
        if (context !== null && options.reply?.placement === "data") {
            asRecord(built.data).contextInfo = context;
        }
        await postInbound(instance, built);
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
        const context = quoteContext(options);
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
        if (context !== null && options.reply?.placement === "documentWithCaption") {
            await postInbound(
                instance,
                envelope(instance, options, "documentWithCaptionMessage", {
                    documentWithCaptionMessage: {
                        message: {
                            documentMessage: { ...documentMessage, contextInfo: context },
                        },
                    },
                }),
            );
            return;
        }
        if (context !== null && options.reply?.placement !== "data") {
            documentMessage.contextInfo = context;
        }
        const built = envelope(instance, options, "documentMessage", { documentMessage });
        if (context !== null && options.reply?.placement === "data") {
            asRecord(built.data).contextInfo = context;
        }
        await postInbound(instance, built);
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
        const context = quoteContext(options);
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
        if (context !== null && options.reply?.placement !== "data") {
            const forwarded =
                media.contextInfo !== null && typeof media.contextInfo === "object"
                    ? (media.contextInfo as Record<string, unknown>)
                    : {};
            media.contextInfo = { ...forwarded, ...context };
        }
        media.fileLength = options.fileLength ?? Buffer.from(base64, "base64").length;
        state.mediaByMessageId.set(asString(key.id), { base64, mimetype, fileName });
        const built = envelope(instance, options, messageKey, { [messageKey]: media });
        if (context !== null && options.reply?.placement === "data") {
            asRecord(built.data).contextInfo = context;
        }
        await postInbound(instance, built);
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

    async function setUnknownNumbers(instance: string, numbers: string[]): Promise<void> {
        const state = ensureInstance(instance);
        const next = new Set<string>();
        for (const raw of numbers) {
            const digits = raw.replace(/\D/g, "");
            if (digits === "") {
                continue;
            }
            next.add(digits);
            next.add(jidDigits(whatsappJidForNumber(digits)));
        }
        state.unknownNumbers = next;
    }

    async function failNumberCheck(instance: string, rule: NumberCheckFailureRule): Promise<void> {
        ensureInstance(instance).checkFailures.push({ ...rule });
    }

    async function clearNumberCheckFailures(instance: string): Promise<void> {
        ensureInstance(instance).checkFailures = [];
    }

    async function failSend(instance: string, rule: SendFailureRule): Promise<void> {
        ensureInstance(instance).failures.push({ ...rule });
    }

    async function clearFailures(instance: string): Promise<void> {
        ensureInstance(instance).failures = [];
    }

    async function rejected(instance: string): Promise<OutboundRecord[]> {
        const state = instances.get(instance);
        return state ? state.rejectedOutbound.map((record) => ({ ...record })) : [];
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
        setUnknownNumbers,
        failNumberCheck,
        clearNumberCheckFailures,
        failSend,
        clearFailures,
        rejected,
        stop,
    };
}
