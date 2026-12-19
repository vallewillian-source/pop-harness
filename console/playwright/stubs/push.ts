import { createHash, generateKeyPairSync, randomBytes, type KeyObject } from "node:crypto";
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

export interface PushStubOptions {
    endpoint: string;
    permission?: "granted" | "denied" | "default";
}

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
    return {
        p256dh: uncompressedPublicKey(pair.publicKey),
        auth: randomBytes(16).toString("base64url"),
    };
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
    const keys = generateSubscriptionKeys();
    const permission = options.permission ?? "granted";
    await context.addInitScript(
        (config: { endpoint: string; p256dh: string; auth: string; permission: string }) => {
            let current: {
                endpoint: string;
                keys: { p256dh: string; auth: string };
                toJSON(): { endpoint: string; keys: { p256dh: string; auth: string } };
                unsubscribe(): Promise<boolean>;
            } | null = null;
            const makeSubscription = () => ({
                endpoint: config.endpoint,
                keys: { p256dh: config.p256dh, auth: config.auth },
                toJSON() {
                    return {
                        endpoint: config.endpoint,
                        keys: { p256dh: config.p256dh, auth: config.auth },
                    };
                },
                unsubscribe: async () => {
                    current = null;
                    return true;
                },
            });
            const registration = {
                scope: "/",
                active: null,
                installing: null,
                waiting: null,
                pushManager: {
                    getSubscription: async () => current,
                    subscribe: async () => {
                        current = makeSubscription();
                        return current;
                    },
                },
                update: async () => undefined,
                unregister: async () => true,
                addEventListener: () => undefined,
                removeEventListener: () => undefined,
            };
            const container = {
                controller: null,
                ready: Promise.resolve(registration),
                register: async () => registration,
                getRegistration: async () => registration,
                getRegistrations: async () => [registration],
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
            let currentPermission = config.permission;
            const requestPermission = async () => {
                if (currentPermission === "default") {
                    currentPermission = "granted";
                }
                return currentPermission as NotificationPermission;
            };
            const target =
                typeof globalThis.Notification !== "undefined"
                    ? globalThis.Notification
                    : (Object.assign(function Notification() {
                          return undefined;
                      }, {}) as unknown as typeof Notification);
            try {
                Object.defineProperty(target, "permission", {
                    get: () => currentPermission,
                    configurable: true,
                });
                target.requestPermission = requestPermission;
                if (typeof globalThis.Notification === "undefined") {
                    Object.defineProperty(globalThis, "Notification", {
                        value: target,
                        configurable: true,
                    });
                }
            } catch {
                return;
            }
        },
        {
            endpoint: options.endpoint,
            p256dh: keys.p256dh,
            auth: keys.auth,
            permission,
        },
    );
}
