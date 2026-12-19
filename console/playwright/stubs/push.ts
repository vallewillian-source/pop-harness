import {
    createDecipheriv,
    createECDH,
    createHash,
    generateKeyPairSync,
    hkdfSync,
    randomBytes,
    type KeyObject,
} from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { BrowserContext } from "@playwright/test";

export interface VapidKeys {
    privateKey: string;
    publicKey: string;
    subject: string;
}

export interface SubscriptionKeys {
    p256dh: string;
    auth: string;
    privateKey: string;
}

export interface PushDeliveryRecord {
    path: string;
    url: string;
    method: string;
    headers: Record<string, string>;
    bodyLength: number;
    bodyBase64: string;
    bodySha256: string;
    receivedAt: string;
}

export interface PushSink {
    url: string;
    reset(endpoint?: string): Promise<void>;
    records(endpoint?: string): Promise<PushDeliveryRecord[]>;
    counts(): Promise<Record<string, number>>;
    stop(): Promise<void>;
}

export interface PushStubVisibility {
    hidden: boolean;
    focused: boolean;
}

export interface PushStubFailure {
    name: string;
    message: string;
}

export type PushStubPermission = "granted" | "denied" | "default";

export interface PushStubOptions {
    endpoint: string;
    permission?: PushStubPermission;
    nextPermission?: PushStubPermission;
    keys?: SubscriptionKeys;
    subscribeFailure?: PushStubFailure | null;
    brave?: boolean;
    noPushManager?: boolean;
    noServiceWorkerRegistration?: boolean;
    insecureContext?: boolean;
    visibility?: PushStubVisibility;
}

export interface PushStubPermissionRequest {
    inClick: boolean;
    userActivation: boolean;
    permission: string;
    at: number;
}

export interface PushStubNotification {
    title: string;
    body: string;
    tag: string | null;
    silent: boolean;
    url: string | null;
}

export interface PushStubState {
    permissionRequests: PushStubPermissionRequest[];
    subscribeCalls: number;
    unsubscribeCalls: number;
    notifications: PushStubNotification[];
    shownNotifications: PushStubNotification[];
    chimes: Array<{ frequency: number; at: number; start: number }>;
    templateMessages: unknown[];
    permission: string;
    subscriptionActive: boolean;
}

export interface PushStubVisibilityInput {
    hidden?: boolean;
    focused?: boolean;
}

type BrowserStub = PushStubState & {
    setVisibility(next: PushStubVisibilityInput): void;
};

type BrowserSubscription = {
    endpoint: string;
    options: { applicationServerKey: unknown };
    keys: { p256dh: string; auth: string };
    toJSON(): { endpoint: string; keys: { p256dh: string; auth: string } };
    unsubscribe(): Promise<boolean>;
};

type InitPushConfig = {
    endpoint: string;
    p256dh: string;
    auth: string;
    permission: PushStubPermission;
    nextPermission: PushStubPermission;
    subscribeFailure: PushStubFailure | null;
    brave: boolean;
    noPushManager: boolean;
    noServiceWorkerRegistration: boolean;
    insecureContext: boolean;
    visibility: PushStubVisibility;
};

const VAPID_SUBJECT = "mailto:e2e@e2e.invalid";

function uncompressedPublicKey(publicKey: KeyObject): string {
    const jwk = publicKey.export({ format: "jwk" }) as { x?: string; y?: string };
    if (typeof jwk.x !== "string" || typeof jwk.y !== "string") {
        throw new Error("could not export the P-256 public key coordinates");
    }
    const x = Buffer.from(jwk.x, "base64url");
    const y = Buffer.from(jwk.y, "base64url");
    if (x.length !== 32 || y.length !== 32) {
        throw new Error("unexpected P-256 public key coordinate length");
    }
    return Buffer.concat([Buffer.from([0x04]), x, y]).toString("base64url");
}

let cachedVapid: VapidKeys | null = null;

export function vapidKeys(): VapidKeys {
    if (cachedVapid !== null) {
        return cachedVapid;
    }
    const pair = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
    const privateJwk = pair.privateKey.export({ format: "jwk" }) as { d?: string };
    if (typeof privateJwk.d !== "string") {
        throw new Error("could not export the P-256 private key");
    }
    const privateBytes = Buffer.from(privateJwk.d, "base64url");
    if (privateBytes.length !== 32) {
        throw new Error("unexpected P-256 private key length");
    }
    cachedVapid = {
        privateKey: privateBytes.toString("base64url"),
        publicKey: uncompressedPublicKey(pair.publicKey),
        subject: VAPID_SUBJECT,
    };
    return cachedVapid;
}

export function generateSubscriptionKeys(): SubscriptionKeys {
    const pair = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
    const privateJwk = pair.privateKey.export({ format: "jwk" }) as { d?: string };
    if (typeof privateJwk.d !== "string") {
        throw new Error("could not export the P-256 private key");
    }
    return {
        p256dh: uncompressedPublicKey(pair.publicKey),
        auth: randomBytes(16).toString("base64url"),
        privateKey: privateJwk.d,
    };
}

function decodeBase64Url(value: string): Buffer {
    const padding = "=".repeat((4 - (value.length % 4)) % 4);
    return Buffer.from(value.replace(/-/g, "+").replace(/_/g, "/") + padding, "base64");
}

function hkdf(salt: Buffer, secret: Buffer, info: Buffer, length: number): Buffer {
    return Buffer.from(hkdfSync("sha256", secret, salt, info, length));
}

export function decryptPushPayload(
    record: PushDeliveryRecord,
    keys: SubscriptionKeys,
): Record<string, unknown> {
    const body = Buffer.from(record.bodyBase64, "base64");
    if (body.length < 22) {
        throw new Error("push delivery body is too short for an aes128gcm record");
    }
    const salt = body.subarray(0, 16);
    const idLength = body[20] ?? 0;
    if (idLength < 1 || 21 + idLength > body.length) {
        throw new Error("push delivery body carries an invalid key id");
    }
    const asPublic = body.subarray(21, 21 + idLength);
    const recordData = body.subarray(21 + idLength);
    if (recordData.length <= 16) {
        throw new Error("push delivery body carries no encrypted payload");
    }
    const uaPublic = decodeBase64Url(keys.p256dh);
    const authSecret = decodeBase64Url(keys.auth);
    const privateKey = decodeBase64Url(keys.privateKey);
    const ecdh = createECDH("prime256v1");
    ecdh.setPrivateKey(privateKey);
    const shared = ecdh.computeSecret(asPublic);
    const info = Buffer.concat([
        Buffer.from("WebPush: info\0", "latin1"),
        uaPublic,
        asPublic,
    ]);
    const ikm = hkdf(authSecret, shared, info, 32);
    const cek = hkdf(salt, ikm, Buffer.from("Content-Encoding: aes128gcm\0", "latin1"), 16);
    const nonce = hkdf(salt, ikm, Buffer.from("Content-Encoding: nonce\0", "latin1"), 12);
    const tag = recordData.subarray(recordData.length - 16);
    const ciphertext = recordData.subarray(0, recordData.length - 16);
    const decipher = createDecipheriv("aes-128-gcm", cek, nonce);
    decipher.setAuthTag(tag);
    const plaintext = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
    let end = plaintext.length;
    while (end > 0 && plaintext[end - 1] === 0x00) {
        end -= 1;
    }
    if (end > 0 && plaintext[end - 1] === 0x02) {
        end -= 1;
    }
    const parsed: unknown = JSON.parse(plaintext.subarray(0, end).toString("utf8"));
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw new Error("decrypted push payload is not a JSON object");
    }
    return parsed as Record<string, unknown>;
}

function normalizePath(endpoint: string): string {
    if (endpoint.startsWith("/")) {
        return endpoint;
    }
    try {
        return new URL(endpoint).pathname;
    } catch {
        return endpoint;
    }
}

async function readBody(request: IncomingMessage): Promise<Buffer> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk as Uint8Array));
    }
    return Buffer.concat(chunks);
}

function sendJson(response: ServerResponse, status: number, value: unknown): void {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(value));
}

export async function startPushSink(): Promise<PushSink> {
    const deliveries: PushDeliveryRecord[] = [];

    function filtered(endpoint: string | undefined): PushDeliveryRecord[] {
        if (endpoint === undefined || endpoint.trim() === "") {
            return deliveries;
        }
        const wanted = normalizePath(endpoint.trim());
        return deliveries.filter((record) => record.path === wanted);
    }

    async function handle(request: IncomingMessage, response: ServerResponse): Promise<void> {
        const parsed = new URL(request.url ?? "/", "http://127.0.0.1");
        const method = request.method ?? "GET";
        if (parsed.pathname === "/__e2e/push/reset" && method === "POST") {
            const raw = await readBody(request);
            let endpoint = parsed.searchParams.get("endpoint") ?? "";
            if (endpoint === "" && raw.length > 0) {
                try {
                    const payload = JSON.parse(raw.toString("utf8")) as { endpoint?: unknown };
                    if (typeof payload.endpoint === "string") {
                        endpoint = payload.endpoint;
                    }
                } catch {
                    endpoint = "";
                }
            }
            if (endpoint === "") {
                deliveries.length = 0;
            } else {
                const wanted = normalizePath(endpoint);
                for (let index = deliveries.length - 1; index >= 0; index -= 1) {
                    if (deliveries[index]?.path === wanted) {
                        deliveries.splice(index, 1);
                    }
                }
            }
            sendJson(response, 200, { ok: true, remaining: deliveries.length });
            return;
        }
        if (parsed.pathname === "/__e2e/push/records" && method === "GET") {
            const endpoint = parsed.searchParams.get("endpoint") ?? undefined;
            sendJson(response, 200, { records: filtered(endpoint) });
            return;
        }
        if (parsed.pathname === "/__e2e/push/counts" && method === "GET") {
            const counts: Record<string, number> = {};
            for (const record of deliveries) {
                counts[record.path] = (counts[record.path] ?? 0) + 1;
            }
            sendJson(response, 200, { counts });
            return;
        }
        if (method === "POST" && parsed.pathname.startsWith("/push/")) {
            const body = await readBody(request);
            const headers: Record<string, string> = {};
            for (const [name, value] of Object.entries(request.headers)) {
                if (typeof value === "string") {
                    headers[name.toLowerCase()] = value;
                } else if (Array.isArray(value)) {
                    headers[name.toLowerCase()] = value.join(", ");
                }
            }
            deliveries.push({
                path: parsed.pathname,
                url: `http://${request.headers.host ?? "127.0.0.1"}${parsed.pathname}${parsed.search}`,
                method,
                headers,
                bodyLength: body.length,
                bodyBase64: body.toString("base64"),
                bodySha256: createHash("sha256").update(body).digest("hex"),
                receivedAt: new Date().toISOString(),
            });
            response.writeHead(201, { "content-type": "application/json" });
            response.end(JSON.stringify({ accepted: true }));
            return;
        }
        sendJson(response, 404, { error: "not_found" });
    }

    const server = createServer((request, response) => {
        handle(request, response).catch(() => {
            if (!response.headersSent) {
                sendJson(response, 500, { error: "push_sink_failed" });
            } else {
                response.end();
            }
        });
    });

    await new Promise<void>((resolvePromise, rejectPromise) => {
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => resolvePromise());
    });
    const address = server.address() as AddressInfo;
    const url = `http://127.0.0.1:${address.port}`;

    return {
        url,
        reset: async (endpoint) => {
            const query = endpoint === undefined ? "" : `?endpoint=${encodeURIComponent(endpoint)}`;
            const response = await fetch(`${url}/__e2e/push/reset${query}`, {
                method: "POST",
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink reset answered HTTP ${response.status}`);
            }
        },
        records: async (endpoint) => {
            const query = endpoint === undefined ? "" : `?endpoint=${encodeURIComponent(endpoint)}`;
            const response = await fetch(`${url}/__e2e/push/records${query}`, {
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink records answered HTTP ${response.status}`);
            }
            const body = (await response.json()) as { records?: PushDeliveryRecord[] };
            return Array.isArray(body.records) ? body.records : [];
        },
        counts: async () => {
            const response = await fetch(`${url}/__e2e/push/counts`, {
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink counts answered HTTP ${response.status}`);
            }
            const body = (await response.json()) as { counts?: Record<string, number> };
            return body.counts ?? {};
        },
        stop: async () => {
            server.closeAllConnections();
            await new Promise<void>((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        },
    };
}

export async function installPushStub(
    context: BrowserContext,
    options: PushStubOptions,
): Promise<void> {
    const keys = options.keys ?? generateSubscriptionKeys();
    const permission = options.permission ?? "granted";
    const nextPermission = options.nextPermission ?? "granted";
    await context.addInitScript(
        (config: InitPushConfig) => {
            let inClick = false;
            window.addEventListener(
                "click",
                () => {
                    inClick = true;
                },
                true,
            );
            window.addEventListener(
                "click",
                () => {
                    inClick = false;
                },
                false,
            );
            const visibility = {
                hidden: config.visibility.hidden === true,
                focused: config.visibility.focused !== false,
            };
            let currentPermission: NotificationPermission =
                config.permission === "granted" ||
                config.permission === "denied" ||
                config.permission === "default"
                    ? config.permission
                    : "default";
            let current: BrowserSubscription | null = null;
            const stub: BrowserStub = {
                permissionRequests: [],
                subscribeCalls: 0,
                unsubscribeCalls: 0,
                notifications: [],
                shownNotifications: [],
                chimes: [],
                templateMessages: [],
                permission: currentPermission,
                subscriptionActive: false,
                setVisibility(next) {
                    if (typeof next?.hidden === "boolean") visibility.hidden = next.hidden;
                    if (typeof next?.focused === "boolean") visibility.focused = next.focused;
                    try {
                        document.dispatchEvent(new Event("visibilitychange"));
                    } catch {
                        return;
                    }
                },
            };
            const urlFromOptions = (options?: NotificationOptions): string | null => {
                const data = (options as { data?: { url?: unknown } } | undefined)?.data;
                return data !== undefined && typeof data.url === "string" ? data.url : null;
            };
            const recordFromOptions = (
                title: string,
                options?: NotificationOptions,
            ): PushStubNotification => ({
                title: String(title),
                body: typeof options?.body === "string" ? options.body : "",
                tag: typeof options?.tag === "string" ? options.tag : null,
                silent: options?.silent === true,
                url: urlFromOptions(options),
            });
            const requestPermission = (
                callback?: (result: NotificationPermission) => void,
            ): Promise<NotificationPermission> => {
                const resolved: NotificationPermission =
                    currentPermission === "default"
                        ? config.nextPermission === "granted" ||
                          config.nextPermission === "denied" ||
                          config.nextPermission === "default"
                            ? config.nextPermission
                            : "granted"
                        : currentPermission;
                stub.permissionRequests.push({
                    inClick,
                    userActivation: Boolean(navigator.userActivation?.isActive),
                    permission: resolved,
                    at: Date.now(),
                });
                currentPermission = resolved;
                stub.permission = resolved;
                if (typeof callback === "function") {
                    try {
                        callback(resolved);
                    } catch {
                        return Promise.resolve(resolved);
                    }
                }
                return Promise.resolve(resolved);
            };
            class NotificationStub {
                static requestPermission = requestPermission;
                static permission: NotificationPermission;
                title: string;
                body: string;
                onclick: (() => void) | null = null;
                constructor(title: string, options?: NotificationOptions) {
                    const record = recordFromOptions(title, options);
                    stub.notifications.push(record);
                    this.title = record.title;
                    this.body = record.body;
                }
                close(): void {
                    return;
                }
            }
            Object.defineProperty(NotificationStub, "permission", {
                get: () => currentPermission,
                configurable: true,
            });
            try {
                Object.defineProperty(globalThis, "Notification", {
                    value: NotificationStub,
                    configurable: true,
                    writable: true,
                });
            } catch {
                return;
            }
            const permissionStatus = {
                addEventListener: () => undefined,
                removeEventListener: () => undefined,
                onchange: null,
            } as unknown as PermissionStatus;
            Object.defineProperty(permissionStatus, "state", {
                get: () => (currentPermission === "default" ? "prompt" : currentPermission),
            });
            try {
                const permissions = navigator.permissions;
                if (permissions !== undefined && typeof permissions.query === "function") {
                    const original = permissions.query.bind(permissions);
                    Object.defineProperty(permissions, "query", {
                        configurable: true,
                        value: (descriptor: PermissionDescriptor) =>
                            descriptor?.name === "notifications"
                                ? Promise.resolve(permissionStatus)
                                : original(descriptor),
                    });
                }
            } catch {
                void permissionStatus;
            }
            const makeSubscription = (applicationServerKey: unknown): BrowserSubscription => ({
                endpoint: config.endpoint,
                options: { applicationServerKey: applicationServerKey ?? null },
                keys: { p256dh: config.p256dh, auth: config.auth },
                toJSON() {
                    return {
                        endpoint: config.endpoint,
                        keys: { p256dh: config.p256dh, auth: config.auth },
                    };
                },
                unsubscribe: async () => {
                    stub.unsubscribeCalls += 1;
                    current = null;
                    stub.subscriptionActive = false;
                    return true;
                },
            });
            const pushManager = {
                getSubscription: async () => current,
                subscribe: async (subscribeOptions?: PushSubscriptionOptionsInit) => {
                    stub.subscribeCalls += 1;
                    if (config.subscribeFailure !== null) {
                        const failure = new Error(config.subscribeFailure.message);
                        failure.name = config.subscribeFailure.name;
                        throw failure;
                    }
                    current = makeSubscription(subscribeOptions?.applicationServerKey ?? null);
                    stub.subscriptionActive = true;
                    return current;
                },
            };
            const registration = {
                scope: "/",
                active: {
                    postMessage: (message: unknown) => {
                        stub.templateMessages.push(message);
                    },
                },
                installing: null,
                waiting: null,
                pushManager,
                showNotification: async (title: string, options?: NotificationOptions) => {
                    stub.shownNotifications.push(recordFromOptions(title, options));
                },
                getNotifications: async () => [] as Notification[],
                update: async () => undefined,
                unregister: async () => true,
                addEventListener: () => undefined,
                removeEventListener: () => undefined,
            };
            const container = {
                controller: null,
                ready: Promise.resolve(registration),
                register: async () => registration,
                getRegistration: async () =>
                    config.noServiceWorkerRegistration === true ? null : registration,
                getRegistrations: async () =>
                    config.noServiceWorkerRegistration === true ? [] : [registration],
                addEventListener: () => undefined,
                removeEventListener: () => undefined,
            };
            try {
                Object.defineProperty(Navigator.prototype, "serviceWorker", {
                    get: () => container,
                    configurable: true,
                });
            } catch {
                try {
                    Object.defineProperty(navigator, "serviceWorker", {
                        value: container,
                        configurable: true,
                    });
                } catch {
                    return;
                }
            }
            if (config.brave) {
                try {
                    Object.defineProperty(navigator, "brave", {
                        value: { isBrave: () => Promise.resolve(true) },
                        configurable: true,
                    });
                } catch {
                    void stub;
                }
            }
            if (config.noPushManager) {
                try {
                    Object.defineProperty(globalThis, "PushManager", {
                        value: undefined,
                        configurable: true,
                        writable: true,
                    });
                } catch {
                    try {
                        Object.defineProperty(Object.getPrototypeOf(globalThis) as object, "PushManager", {
                            value: undefined,
                            configurable: true,
                            writable: true,
                        });
                    } catch {
                        void stub;
                    }
                }
            }
            if (config.insecureContext) {
                const secureGetter = {
                    get: () => false,
                    configurable: true,
                };
                try {
                    Object.defineProperty(globalThis, "isSecureContext", secureGetter);
                } catch {
                    try {
                        Object.defineProperty(
                            Object.getPrototypeOf(globalThis) as object,
                            "isSecureContext",
                            secureGetter,
                        );
                    } catch {
                        void stub;
                    }
                }
            }
            const installVisibility = (target: object): void => {
                Object.defineProperty(target, "hidden", {
                    get: () => visibility.hidden,
                    configurable: true,
                });
                Object.defineProperty(target, "visibilityState", {
                    get: () => (visibility.hidden ? "hidden" : "visible"),
                    configurable: true,
                });
                Object.defineProperty(target, "hasFocus", {
                    value: () => visibility.focused,
                    configurable: true,
                    writable: true,
                });
            };
            try {
                installVisibility(Document.prototype);
            } catch {
                try {
                    installVisibility(document);
                } catch {
                    void stub;
                }
            }
            class StubAudioContext {
                state = "running";
                currentTime = 0;
                destination = { connect: () => undefined };
                resume(): Promise<void> {
                    return Promise.resolve();
                }
                close(): Promise<void> {
                    return Promise.resolve();
                }
                createOscillator(): {
                    type: string;
                    frequency: { value: number };
                    connect: () => undefined;
                    start: (when?: number) => void;
                    stop: () => undefined;
                } {
                    const frequency = { value: 0 };
                    return {
                        type: "sine",
                        frequency,
                        connect: () => undefined,
                        start: (when?: number) => {
                            stub.chimes.push({
                                frequency: frequency.value,
                                at: Date.now(),
                                start: when ?? 0,
                            });
                        },
                        stop: () => undefined,
                    };
                }
                createGain(): {
                    gain: {
                        setValueAtTime: () => undefined;
                        exponentialRampToValueAtTime: () => undefined;
                    };
                    connect: () => undefined;
                } {
                    return {
                        gain: {
                            setValueAtTime: () => undefined,
                            exponentialRampToValueAtTime: () => undefined,
                        },
                        connect: () => undefined,
                    };
                }
            }
            try {
                Object.defineProperty(globalThis, "AudioContext", {
                    value: StubAudioContext,
                    configurable: true,
                    writable: true,
                });
            } catch {
                void stub;
            }
            try {
                Object.defineProperty(globalThis, "__pophPushStub", {
                    value: stub,
                    configurable: true,
                    writable: true,
                });
            } catch {
                void stub;
            }
        },
        {
            endpoint: options.endpoint,
            p256dh: keys.p256dh,
            auth: keys.auth,
            permission,
            nextPermission,
            subscribeFailure: options.subscribeFailure ?? null,
            brave: options.brave === true,
            noPushManager: options.noPushManager === true,
            noServiceWorkerRegistration: options.noServiceWorkerRegistration === true,
            insecureContext: options.insecureContext === true,
            visibility: {
                hidden: options.visibility?.hidden === true,
                focused: options.visibility?.focused !== false,
            },
        },
    );
}
