import {
    ModuleError,
    type ModuleRequest,
    type ModuleRequestMethod,
    type ModuleResponse,
} from "./contract";
import { fetchBounded, safeDecode, type FetchFn } from "./manifest";

export const MODULE_REQUEST_METHODS: readonly ModuleRequestMethod[] = [
    "GET",
    "POST",
    "PUT",
    "PATCH",
    "DELETE",
];

export const MODULE_REQUEST_TIMEOUT_MS = 10_000;
export const MODULE_REQUEST_MAX_TIMEOUT_MS = 30_000;
const MAX_HEADER_VALUE_LENGTH = 512;

const ALLOWED_HEADERS: ReadonlySet<string> = new Set(["if-match", "idempotency-key"]);

export type ModuleRequestProbe = {
    readonly api: string;
    readonly getBearer: () => string | null;
    readonly refreshForTab?: () => Promise<string | null>;
    readonly fetcher?: FetchFn;
    readonly origin?: string;
};

export function moduleRequestPath(api: string, path: string, origin: string): string {
    if (
        typeof path !== "string" ||
        path.trim() === "" ||
        path.includes("\\") ||
        path.includes("#") ||
        path.startsWith("//")
    ) {
        throw new ModuleError("path_denied");
    }
    if (!path.startsWith("/")) {
        throw new ModuleError("path_denied");
    }
    let url: URL;
    try {
        url = new URL(path, origin);
    } catch {
        throw new ModuleError("path_denied");
    }
    if (url.origin !== origin) throw new ModuleError("path_denied");
    if (!url.pathname.startsWith(api)) throw new ModuleError("path_denied");
    const segments = url.pathname
        .split("/")
        .filter((segment) => segment !== "")
        .map(safeDecode);
    for (const segment of segments) {
        if (
            segment === ".." ||
            segment === "." ||
            segment.includes("/") ||
            segment.includes("\\") ||
            segment.includes("\0")
        ) {
            throw new ModuleError("path_denied");
        }
    }
    return `${url.pathname}${url.search}`;
}

function normalizeMethod(method: string): ModuleRequestMethod {
    if (typeof method !== "string") throw new ModuleError("method_denied");
    const upper = method.trim().toUpperCase();
    if (!(MODULE_REQUEST_METHODS as readonly string[]).includes(upper)) {
        throw new ModuleError("method_denied");
    }
    return upper as ModuleRequestMethod;
}

function checkedHeaderValue(value: string): string {
    if (
        typeof value !== "string" ||
        value.includes("\r") ||
        value.includes("\n") ||
        value.includes("\0") ||
        [...value].length > MAX_HEADER_VALUE_LENGTH
    ) {
        throw new ModuleError("header_denied");
    }
    return value;
}

export function validateModuleRequestHeaders(request: ModuleRequest): Record<string, string> {
    const headers: Record<string, string> = {};
    const seen = new Set<string>();
    const offer = (name: string, value: string): void => {
        const lowered = name.toLowerCase();
        if (!ALLOWED_HEADERS.has(lowered)) throw new ModuleError("header_denied");
        if (seen.has(lowered)) throw new ModuleError("header_denied");
        seen.add(lowered);
        headers[lowered] = checkedHeaderValue(value);
    };
    if (request.headers !== undefined) {
        if (typeof request.headers !== "object" || request.headers === null) {
            throw new ModuleError("header_denied");
        }
        for (const [name, value] of Object.entries(request.headers)) {
            if (typeof value !== "string") throw new ModuleError("header_denied");
            offer(name, value);
        }
    }
    if (request.ifMatch !== undefined) offer("If-Match", request.ifMatch);
    if (request.idempotencyKey !== undefined) offer("Idempotency-Key", request.idempotencyKey);
    return headers;
}

function boundedTimeout(timeoutMs: number | undefined): number {
    if (timeoutMs === undefined) return MODULE_REQUEST_TIMEOUT_MS;
    if (typeof timeoutMs !== "number" || !Number.isFinite(timeoutMs) || timeoutMs <= 0) {
        throw new ModuleError("invalid_timeout");
    }
    return Math.min(Math.ceil(timeoutMs), MODULE_REQUEST_MAX_TIMEOUT_MS);
}

async function sendOnce(
    probe: ModuleRequestProbe,
    target: string,
    method: ModuleRequestMethod,
    extraHeaders: Record<string, string>,
    request: ModuleRequest,
    bearer: string,
    timeoutMs: number,
): Promise<ModuleResponse> {
    const headers = new Headers({ accept: "application/json" });
    headers.set("authorization", `Bearer ${bearer}`);
    for (const [name, value] of Object.entries(extraHeaders)) {
        headers.set(name, value);
    }
    const init: RequestInit = {
        method,
        headers,
        cache: "no-store",
        credentials: "same-origin",
        signal: request.signal,
    };
    if (request.body !== undefined && method !== "GET") {
        headers.set("content-type", "application/json");
        init.body = JSON.stringify(request.body);
    }
    const response = await fetchBounded(target, init, timeoutMs, probe.fetcher);
    const text = await response.text();
    let body: unknown;
    if (text !== "") {
        try {
            body = JSON.parse(text) as unknown;
        } catch {
            body = text;
        }
    }
    const etag = response.headers.get("etag");
    return etag === null
        ? { status: response.status, body }
        : { status: response.status, body, etag };
}

export async function sendModuleRequest(
    probe: ModuleRequestProbe,
    request: ModuleRequest,
): Promise<ModuleResponse> {
    const method = normalizeMethod(request.method);
    const origin = probe.origin ?? window.location.origin;
    const target = moduleRequestPath(probe.api, request.path, origin);
    const extraHeaders = validateModuleRequestHeaders(request);
    const timeoutMs = boundedTimeout(request.timeoutMs);
    const bearer = probe.getBearer();
    if (bearer === null || bearer.trim() === "") {
        throw new ModuleError("missing_bearer");
    }
    const first = await sendOnce(probe, target, method, extraHeaders, request, bearer, timeoutMs);
    if (first.status !== 401 || probe.refreshForTab === undefined) {
        return first;
    }
    let refreshed: string | null;
    try {
        refreshed = await probe.refreshForTab();
    } catch {
        return first;
    }
    if (refreshed === null || refreshed.trim() === "") {
        return first;
    }
    return sendOnce(probe, target, method, extraHeaders, request, refreshed, timeoutMs);
}
