import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import type { EvolutionSink } from "../stubs/evolution";
import type { E2eUser, Identity, MintExtra } from "../stubs/identity";

export interface RunLlm {
    url: string;
    model: string;
    keyEnv: string;
    external: boolean;
}

export interface RunSink {
    url: string;
    apiKey: string;
    proxyUrl: string;
}

export interface RunIdentity {
    issuer: string;
    audience: string;
    jwksFile: string;
}

export interface RunPush {
    url: string;
}

export interface RunTranscription {
    url: string;
    model: string;
    keyEnv: string;
}

export interface RuntimeRun {
    booted: boolean;
    reason?: string;
    baseUrl?: string;
    globalToken?: string;
    dataDir?: string;
    logFile?: string;
    binary?: string;
    binarySha256?: string;
    harnessSha?: string;
    outDir: string;
    startedAt: string;
    llm?: RunLlm;
    sink?: RunSink;
    identity?: RunIdentity;
    push?: RunPush;
    transcription?: RunTranscription;
    bridgeUrl?: string;
}

export interface BridgeServer {
    url: string;
    stop(): Promise<void>;
}

export interface ProxyServer {
    url: string;
    stop(): Promise<void>;
}

export interface BridgeDeps {
    sink: EvolutionSink;
    identity: Identity;
    onShutdown(): Promise<void>;
}

const RUN_FILE = "run.json";

export function e2eOutDir(): string {
    const fromEnv = (process.env.POPH_E2E_OUT ?? "").trim();
    if (fromEnv !== "") {
        return resolve(fromEnv);
    }
    return resolve(join(process.cwd(), "playwright", ".output"));
}

export function runJsonPath(outDir: string): string {
    return join(resolve(outDir), RUN_FILE);
}

export function writeRunJson(outDir: string, run: RuntimeRun): void {
    const dir = resolve(outDir);
    mkdirSync(dir, { recursive: true });
    writeFileSync(runJsonPath(dir), `${JSON.stringify(run, null, 2)}\n`, { mode: 0o600 });
}

export function readRunJson(outDir: string): RuntimeRun {
    const path = runJsonPath(outDir);
    if (!existsSync(path)) {
        throw new Error(
            `e2e run record is missing at ${path}; run with scripts/console-e2e.sh --binary <poph> so global setup boots the stack`,
        );
    }
    const parsed = JSON.parse(readFileSync(path, "utf8")) as RuntimeRun;
    if (parsed.booted !== true) {
        throw new Error(
            `e2e stack did not boot: ${parsed.reason ?? "unknown reason"}; pass --binary <poph> to scripts/console-e2e.sh`,
        );
    }
    if (!parsed.baseUrl || !parsed.globalToken || !parsed.llm || !parsed.sink || !parsed.identity || !parsed.push || !parsed.bridgeUrl || !parsed.binary) {
        throw new Error("e2e run record is incomplete; rerun the suite so global setup rewrites it");
    }
    return parsed;
}

export function sha256File(path: string): string {
    return createHash("sha256").update(readFileSync(path)).digest("hex");
}

export function localModelsDir(): string {
    const override = (process.env.POPH_E2E_MODELS_DIR ?? "").trim();
    if (override !== "") {
        return resolve(override);
    }
    return join(homedir(), ".cache", "pop-harness-console-e2e", "models");
}

async function readBody(request: IncomingMessage): Promise<Buffer> {
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk as Uint8Array));
    }
    return Buffer.concat(chunks);
}

function sendJson(response: ServerResponse, status: number, value: unknown): void {
    const body = JSON.stringify(value);
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end(body);
}

async function listen(server: ReturnType<typeof createServer>): Promise<string> {
    await new Promise<void>((resolvePromise, rejectPromise) => {
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => resolvePromise());
    });
    const address = server.address() as AddressInfo;
    return `http://127.0.0.1:${address.port}`;
}

async function closeServer(server: ReturnType<typeof createServer>): Promise<void> {
    server.closeAllConnections();
    await new Promise<void>((resolvePromise) => {
        server.close(() => resolvePromise());
    });
}

export async function startEvolutionProxy(sinkUrl: string, sinkApiKey: string): Promise<ProxyServer> {
    const upstream = sinkUrl.replace(/\/+$/, "");
    const server = createServer((request, response) => {
        void (async () => {
            try {
                const body = await readBody(request);
                const headers: Record<string, string> = {};
                for (const [name, value] of Object.entries(request.headers)) {
                    const lowered = name.toLowerCase();
                    if (lowered === "host" || lowered === "connection" || lowered === "apikey" || lowered === "content-length") {
                        continue;
                    }
                    if (typeof value === "string") {
                        headers[lowered] = value;
                    }
                }
                headers.apikey = sinkApiKey;
                const method = request.method ?? "GET";
                const init: RequestInit = { method, headers };
                if (body.length > 0 && method !== "GET" && method !== "HEAD") {
                    init.body = new Uint8Array(body.buffer, body.byteOffset, body.byteLength) as unknown as BodyInit;
                }
                const reply = await fetch(`${upstream}${request.url ?? "/"}`, init);
                const replyBody = Buffer.from(await reply.arrayBuffer());
                response.writeHead(reply.status, {
                    "Content-Type": reply.headers.get("content-type") ?? "application/json",
                });
                response.end(replyBody);
            } catch (error) {
                const message = error instanceof Error ? error.message : String(error);
                if (!response.headersSent) {
                    sendJson(response, 502, { error: "proxy_failed", message });
                } else {
                    response.end();
                }
            }
        })();
    });
    const url = await listen(server);
    let stopped = false;
    return {
        url,
        stop: async () => {
            if (stopped) {
                return;
            }
            stopped = true;
            await closeServer(server);
        },
    };
}

interface MintPayload {
    user?: E2eUser;
    extra?: MintExtra;
}

interface SinkPayload {
    instance?: string;
    contacts?: unknown;
    numbers?: unknown;
    options?: Record<string, unknown>;
    state?: unknown;
    number?: unknown;
    contact?: unknown;
    jid?: unknown;
    url?: unknown;
    rule?: unknown;
}

function parseJson(body: Buffer): Record<string, unknown> {
    if (body.length === 0) {
        return {};
    }
    const parsed = JSON.parse(body.toString("utf8")) as Record<string, unknown>;
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) ? parsed : {};
}

export async function startRuntimeBridge(deps: BridgeDeps): Promise<BridgeServer> {
    const server = createServer((request, response) => {
        void (async () => {
            try {
                const path = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
                if (request.method === "GET" && path === "/__e2e/bridge/health") {
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (request.method !== "POST") {
                    sendJson(response, 404, { error: "not_found" });
                    return;
                }
                const payload = parseJson(await readBody(request)) as MintPayload & SinkPayload;
                if (path === "/__e2e/bridge/mint") {
                    const user = payload.user;
                    if (!user || typeof user.sub !== "string") {
                        sendJson(response, 400, { error: "mint needs a user" });
                        return;
                    }
                    const token = deps.identity.mint(user, payload.extra ?? {});
                    sendJson(response, 200, { token });
                    return;
                }
                if (path === "/__e2e/bridge/shutdown") {
                    sendJson(response, 200, { ok: true });
                    setTimeout(() => {
                        void deps.onShutdown().catch(() => undefined);
                    }, 10);
                    return;
                }
                if (path === "/__e2e/bridge/sink/profile-picture") {
                    const contact =
                        typeof payload.contact === "string"
                            ? payload.contact
                            : typeof payload.jid === "string"
                              ? payload.jid
                              : "";
                    if (contact === "") {
                        sendJson(response, 400, { error: "profile picture needs a contact" });
                        return;
                    }
                    if (deps.sink.setProfilePicture === undefined) {
                        sendJson(response, 500, { error: "the sink has no profile picture control" });
                        return;
                    }
                    const url = typeof payload.url === "string" ? payload.url : null;
                    await deps.sink.setProfilePicture(contact, url);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                const instance = typeof payload.instance === "string" ? payload.instance : "";
                if (instance === "") {
                    sendJson(response, 400, { error: "bridge call needs an instance" });
                    return;
                }
                const options = (payload.options ?? {}) as never;
                if (path === "/__e2e/bridge/sink/open") {
                    await deps.sink.open(instance);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/webhook") {
                    sendJson(response, 200, await deps.sink.webhook(instance));
                    return;
                }
                if (path === "/__e2e/bridge/sink/outbound") {
                    sendJson(response, 200, await deps.sink.outbound(instance));
                    return;
                }
                if (path === "/__e2e/bridge/sink/rejected") {
                    sendJson(response, 200, await deps.sink.rejected(instance));
                    return;
                }
                if (path === "/__e2e/bridge/sink/fail-send") {
                    await deps.sink.failSend(instance, (payload.rule ?? {}) as never);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/fail-check") {
                    if (deps.sink.failNumberCheck === undefined) {
                        sendJson(response, 500, { error: "the sink has no number check failure control" });
                        return;
                    }
                    await deps.sink.failNumberCheck(instance, (payload.rule ?? {}) as never);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/clear-check-failures") {
                    if (deps.sink.clearNumberCheckFailures === undefined) {
                        sendJson(response, 500, { error: "the sink has no number check failure control" });
                        return;
                    }
                    await deps.sink.clearNumberCheckFailures(instance);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/clear-failures") {
                    await deps.sink.clearFailures(instance);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/connection") {
                    const state = typeof payload.state === "string" ? payload.state : "";
                    if (state === "") {
                        sendJson(response, 400, { error: "connection update needs a state" });
                        return;
                    }
                    if (deps.sink.connectionUpdate === undefined) {
                        sendJson(response, 500, { error: "the sink has no connection update control" });
                        return;
                    }
                    await deps.sink.connectionUpdate(instance, state);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/owner") {
                    const number =
                        typeof payload.number === "string"
                            ? payload.number
                            : typeof payload.number === "number"
                              ? String(payload.number)
                              : "";
                    if (number === "") {
                        sendJson(response, 400, { error: "owner control needs a number" });
                        return;
                    }
                    if (deps.sink.setOwnerNumber === undefined) {
                        sendJson(response, 500, { error: "the sink has no owner control" });
                        return;
                    }
                    await deps.sink.setOwnerNumber(instance, number);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/contacts") {
                    if (deps.sink.setContacts === undefined) {
                        sendJson(response, 500, { error: "the sink has no contacts control" });
                        return;
                    }
                    const contacts = (
                        Array.isArray(payload.contacts) ? payload.contacts : []
                    ) as never;
                    await deps.sink.setContacts(instance, contacts);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/contacts-upsert") {
                    if (deps.sink.contactsUpsert === undefined) {
                        sendJson(response, 500, { error: "the sink has no contacts upsert control" });
                        return;
                    }
                    const contacts = (
                        Array.isArray(payload.contacts) ? payload.contacts : []
                    ) as never;
                    await deps.sink.contactsUpsert(instance, contacts);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/unknown-numbers") {
                    if (deps.sink.setUnknownNumbers === undefined) {
                        sendJson(response, 500, {
                            error: "the sink has no unknown numbers control",
                        });
                        return;
                    }
                    const numbers = Array.isArray(payload.numbers)
                        ? payload.numbers.map((value) => String(value))
                        : [];
                    await deps.sink.setUnknownNumbers(instance, numbers);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/text") {
                    await deps.sink.inbound.text(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/image") {
                    await deps.sink.inbound.image(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/document") {
                    await deps.sink.inbound.document(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/audio") {
                    await deps.sink.inbound.audio(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/video") {
                    await deps.sink.inbound.video(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/sticker") {
                    await deps.sink.inbound.sticker(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                if (path === "/__e2e/bridge/sink/inbound/reaction") {
                    await deps.sink.inbound.reaction(instance, options);
                    sendJson(response, 200, { ok: true });
                    return;
                }
                sendJson(response, 404, { error: "unknown_bridge_route" });
            } catch (error) {
                const message = error instanceof Error ? error.message : String(error);
                if (!response.headersSent) {
                    sendJson(response, 500, { error: message });
                } else {
                    response.end();
                }
            }
        })();
    });
    const url = await listen(server);
    let stopped = false;
    return {
        url,
        stop: async () => {
            if (stopped) {
                return;
            }
            stopped = true;
            await closeServer(server);
        },
    };
}

export async function bridgePost(bridgeUrl: string, path: string, payload: unknown): Promise<unknown> {
    const response = await fetch(`${bridgeUrl.replace(/\/+$/, "")}${path}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(60_000),
    });
    const text = await response.text();
    let parsed: unknown = null;
    if (text !== "") {
        try {
            parsed = JSON.parse(text) as unknown;
        } catch {
            parsed = { raw: text };
        }
    }
    if (!response.ok) {
        const message =
            typeof parsed === "object" && parsed !== null && "error" in parsed
                ? String((parsed as { error: unknown }).error)
                : `bridge answered HTTP ${response.status}`;
        throw new Error(`bridge ${path} failed: ${message}`);
    }
    return parsed;
}
