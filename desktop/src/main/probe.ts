import type { ProbeErrorCode, ProbeResult } from "../shared/bridge.js";
import { isHttpOrigin } from "../shared/product.js";
import { PROBE_TIMEOUT_MS } from "./constants.js";

export type ProbeRequestInit = {
    method: "GET";
    credentials: "omit";
    redirect: "manual";
    cache: "no-store";
    headers: Record<string, string>;
    signal: AbortSignal;
};

export type ProbeFetchResponse = {
    status: number;
    text(): Promise<string>;
};

export type ProbeFetch = (url: string, init: ProbeRequestInit) => Promise<ProbeFetchResponse>;

export type ProbeDeps = {
    fetch: ProbeFetch;
    timeoutMs?: number;
};

type RawResponse = { ok: true; status: number; body: string } | { ok: false; code: ProbeErrorCode };

class ProbeTimeoutError extends Error {
    constructor() {
        super("probe timeout");
        this.name = "ProbeTimeoutError";
    }
}

function errorCodeOf(error: unknown): string | null {
    if (typeof error !== "object" || error === null) {
        return null;
    }
    const record = error as { code?: unknown; errno?: unknown; cause?: unknown };
    if (typeof record.code === "string") {
        return record.code;
    }
    if (typeof record.cause === "object" && record.cause !== null) {
        return errorCodeOf(record.cause);
    }
    return null;
}

function collectMessages(error: unknown, depth: number): string[] {
    if (depth > 4 || error === null || error === undefined) {
        return [];
    }
    if (typeof error === "string") {
        return [error];
    }
    if (typeof error !== "object") {
        return [String(error)];
    }
    const record = error as { message?: unknown; cause?: unknown };
    const parts: string[] = [];
    if (typeof record.message === "string") {
        parts.push(record.message);
    }
    if (record.cause !== undefined) {
        parts.push(...collectMessages(record.cause, depth + 1));
    }
    return parts;
}

function errorMessageOf(error: unknown): string {
    return collectMessages(error, 0).join(" ").toLowerCase();
}

export function classifyProbeError(error: unknown): ProbeErrorCode {
    if (error instanceof ProbeTimeoutError) {
        return "timeout";
    }
    if (error instanceof Error && error.name === "AbortError") {
        return "timeout";
    }
    const code = errorCodeOf(error) ?? "";
    const normalizedCode = code.toUpperCase();
    if (
        normalizedCode.includes("ETIMEDOUT") ||
        normalizedCode.includes("TIMEOUT") ||
        normalizedCode.includes("ERR_TIMED_OUT")
    ) {
        return "timeout";
    }
    if (
        normalizedCode.includes("CERT") ||
        normalizedCode.includes("TLS") ||
        normalizedCode.includes("SSL") ||
        normalizedCode.includes("SELF_SIGNED") ||
        normalizedCode.includes("UNABLE_TO_VERIFY")
    ) {
        return "tls_error";
    }
    const message = errorMessageOf(error);
    if (
        message.includes("err_cert_") ||
        message.includes("err_ssl_") ||
        message.includes("err_tls_") ||
        message.includes("certificate") ||
        message.includes("self signed") ||
        message.includes("self-signed") ||
        message.includes("unable to verify") ||
        message.includes("tls") ||
        message.includes("ssl")
    ) {
        return "tls_error";
    }
    if (message.includes("timed out") || message.includes("timeout")) {
        return "timeout";
    }
    return "unreachable";
}

async function fetchText(url: string, deps: ProbeDeps): Promise<RawResponse> {
    const timeoutMs = deps.timeoutMs ?? PROBE_TIMEOUT_MS;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | null = null;
    let timedOut = false;
    const timeoutPromise = new Promise<never>((_resolve, reject) => {
        timer = setTimeout(() => {
            timedOut = true;
            controller.abort();
            reject(new ProbeTimeoutError());
        }, timeoutMs);
    });
    try {
        const init: ProbeRequestInit = {
            method: "GET",
            credentials: "omit",
            redirect: "manual",
            cache: "no-store",
            headers: { Accept: "application/json, text/plain;q=0.9, */*;q=0.1" },
            signal: controller.signal,
        };
        const response = await Promise.race([deps.fetch(url, init), timeoutPromise]);
        const body = await Promise.race([response.text(), timeoutPromise]);
        return { ok: true, status: response.status, body };
    } catch (error) {
        if (timedOut) {
            return { ok: false, code: "timeout" };
        }
        return { ok: false, code: classifyProbeError(error) };
    } finally {
        if (timer !== null) {
            clearTimeout(timer);
        }
    }
}

type UiConfigParse =
    | { kind: "invalid_json" }
    | { kind: "invalid_response" }
    | { kind: "ok"; productName: string; loginUrl: string };

function parseUiConfig(body: string): UiConfigParse {
    let parsed: unknown;
    try {
        parsed = JSON.parse(body);
    } catch {
        return { kind: "invalid_json" };
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
        return { kind: "invalid_response" };
    }
    const record = parsed as Record<string, unknown>;
    const productName = record["product_name"];
    if (typeof productName !== "string") {
        return { kind: "invalid_response" };
    }
    const loginUrl = typeof record["login_url"] === "string" ? record["login_url"] : "";
    return { kind: "ok", productName, loginUrl };
}

export function loginUrlOrigin(loginUrl: string): string | null {
    if (typeof loginUrl !== "string" || loginUrl.trim() === "") {
        return null;
    }
    let parsed: URL;
    try {
        parsed = new URL(loginUrl);
    } catch {
        return null;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return null;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return null;
    }
    if (parsed.hostname === "") {
        return null;
    }
    return parsed.origin;
}

export async function probeServer(origin: string, deps: ProbeDeps): Promise<ProbeResult> {
    if (!isHttpOrigin(origin)) {
        return { ok: false, code: "invalid_address" };
    }
    const health = await fetchText(`${origin}/healthz`, deps);
    if (!health.ok) {
        return { ok: false, code: health.code };
    }
    if (health.status !== 200) {
        return { ok: false, code: "not_harness" };
    }
    const config = await fetchText(`${origin}/admin/v1/ui-config`, deps);
    if (!config.ok) {
        return { ok: false, code: config.code };
    }
    if (config.status !== 200) {
        return { ok: false, code: "not_harness" };
    }
    const parsed = parseUiConfig(config.body);
    if (parsed.kind === "invalid_json") {
        return { ok: false, code: "not_harness" };
    }
    if (parsed.kind === "invalid_response") {
        return { ok: false, code: "invalid_response" };
    }
    return { ok: true, productName: parsed.productName, loginUrl: parsed.loginUrl };
}
