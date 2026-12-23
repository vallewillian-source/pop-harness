
import type { components } from "./schema";
import { translate } from "../i18n";
import { platform } from "../platform";

export type Org = components["schemas"]["OrgJson"];
export type OrgList = components["schemas"]["ListJson_OrgJson"];
export type ResponseError = components["schemas"]["ErrorResponse"];

export type ListInstance = {
    id: string;
    situation: string;
    orgs: number;
    message?: string | null;
};

export type OrgInList = Org & { agents_active_count?: number };

export type ClusterOrgList = {
    items: OrgInList[];
    next_cursor?: string | null;
    "instances"?: ListInstance[];
};

export class ApiError extends Error {
    readonly status: number;
    readonly "code": string;
    readonly "details"?: unknown;

    constructor(status: number, code: string, message: string, details?: unknown) {
        super(message);
        this.name = "ErroApi";
        this.status = status;
        this["code"] = code;
        this["details"] = details;
    }

    get "unauthorized"(): boolean {
        return this.status === 401;
    }

    get "noServer"(): boolean {
        return this.status === 0;
    }

    get "forbidden"(): boolean {
        return this.status === 403;
    }
}

type ExpiryListener = () => void;
type RefreshHandler = () => Promise<string | null>;

let currentToken: string | null = null;
let onExpire: ExpiryListener | null = null;
let refreshHandler: RefreshHandler | null = null;
let refreshing: Promise<string | null> | null = null;

export function setToken(token: string | null): void {
    currentToken = token;
}

export function getToken(): string | null {
    return currentToken;
}

export function setRefreshHandler(handler: RefreshHandler | null): void {
    refreshHandler = handler;
}

export function whenExpired(listener: ExpiryListener | null): void {
    onExpire = listener;
}

async function renewSession(): Promise<string | null> {
    if (refreshHandler === null) return null;
    if (refreshing !== null) return refreshing;
    refreshing = refreshHandler()
        .then((token) => {
            if (token !== null) currentToken = token;
            return token;
        })
        .catch(() => null)
        .finally(() => {
            refreshing = null;
        });
    return refreshing;
}

function authorization(headers: Headers): Headers {
    if (currentToken !== null) {
        headers.set("authorization", `Bearer ${currentToken}`);
    } else {
        headers.delete("authorization");
    }
    return headers;
}

function networkMessage(error: unknown): string {
    const reason = error instanceof Error ? error.message : String(error);
    return translate("client.networkError", { reason: reason });
}

export type RequestOptions = {
    "closeSession"?: boolean;
};

export async function request<T>(
    path: string,
    init: RequestInit = {},
    options: RequestOptions = {},
): Promise<T> {
    const headers = new Headers(init.headers);
    if (init.body !== undefined && !headers.has("content-type")) {
        headers.set("content-type", "application/json");
    }
    headers.set("accept", "application/json");

    const send = async (): Promise<Response> => {
        try {
            const adapter = platform();
            return await adapter.fetch(`${adapter.apiBase}${path}`, {
                ...init,
                headers: authorization(headers),
            });
        } catch (error) {
            throw new ApiError(0, "network", networkMessage(error));
        }
    };

    let response = await send();
    if (
        response.status === 401 &&
        (options["closeSession"] ?? true) &&
        currentToken !== null
    ) {
        const renewed = await renewSession();
        if (renewed !== null) {
            response = await send();
        }
    }

    if (response.status === 204) {
        return undefined as T;
    }

    const body = readBody(await response.text());
    if (!response.ok) {
        throw responseError(response, body, options["closeSession"] ?? true);
    }

    return body as T;
}

function readBody(text: string): unknown {
    if (!text) return undefined;
    try {
        return JSON.parse(text) as unknown;
    } catch {
        return undefined;
    }
}

function responseError(response: Response, body: unknown, endSession: boolean): ApiError {
    const error = body as Partial<ResponseError> | undefined;
    const fallback = body as { error?: unknown } | undefined;
    const code =
        typeof error?.code === "string"
            ? error.code
            : typeof fallback?.error === "string" && fallback.error !== ""
              ? fallback.error
              : `http_${response.status}`;
    const status = response.status;
    const message =
        typeof error?.message === "string" && error.message
            ? error.message
            : translate("client.httpError", { status });
    if (status === 401 && endSession && currentToken !== null) {
        onExpire?.();
    }
    return new ApiError(status, code, message, error?.details);
}

export async function requestFlow(
    path: string,
    init: RequestInit = {},
    options: RequestOptions = {},
): Promise<Response> {
    const headers = new Headers(init.headers);
    headers.set("accept", "text/event-stream");

    const send = async (): Promise<Response> => {
        try {
            const adapter = platform();
            return await adapter.streamFetch(`${adapter.apiBase}${path}`, {
                ...init,
                headers: authorization(headers),
            });
        } catch (error) {
            if (error instanceof DOMException && error.name === "AbortError") throw error;
            throw new ApiError(0, "network", networkMessage(error));
        }
    };

    let response = await send();
    if (
        response.status === 401 &&
        (options["closeSession"] ?? true) &&
        currentToken !== null
    ) {
        const renewed = await renewSession();
        if (renewed !== null) {
            response = await send();
        }
    }

    if (response.ok) {
        return response;
    }
    const body = readBody(await response.text());
    throw responseError(response, body, options["closeSession"] ?? true);
}

export type BinaryResponse = {
    blob: Blob;
    bytes: Uint8Array;
    mimeType: string;
    headers: Headers;
    status: number;
};

export type BinaryProgressHandler = (loaded: number, total: number | null) => void;

export type BinaryRequestOptions = RequestOptions & {
    headers?: HeadersInit;
    onProgress?: BinaryProgressHandler;
};

function normalizeMimeType(value: string | null): string {
    if (value === null) return "";
    return value.split(";")[0]?.trim().toLowerCase() ?? "";
}

function contentLength(headers: Headers): number | null {
    const raw = headers.get("content-length");
    if (raw === null) return null;
    const trimmed = raw.trim();
    if (!/^\d+$/.test(trimmed)) return null;
    const value = Number(trimmed);
    return Number.isSafeInteger(value) && value > 0 ? value : null;
}

async function readResponseBytes(
    response: Response,
    onProgress?: BinaryProgressHandler,
): Promise<Uint8Array> {
    const total = contentLength(response.headers);
    const body = response.body;
    if (onProgress !== undefined && body !== null && body !== undefined) {
        if (typeof body.getReader === "function") {
            onProgress(0, total);
            const reader = body.getReader();
            const chunks: Uint8Array[] = [];
            let loaded = 0;
            for (;;) {
                const { done, value } = await reader.read();
                if (done) break;
                if (value === undefined) continue;
                chunks.push(value);
                loaded += value.byteLength;
                onProgress(loaded, total);
            }
            const bytes = new Uint8Array(loaded);
            let offset = 0;
            for (const chunk of chunks) {
                bytes.set(chunk, offset);
                offset += chunk.byteLength;
            }
            return bytes;
        }
    }
    if (typeof response.arrayBuffer === "function") {
        const bytes = new Uint8Array(await response.arrayBuffer());
        onProgress?.(bytes.byteLength, total ?? bytes.byteLength);
        return bytes;
    }
    const blob = await response.blob();
    if (typeof blob.arrayBuffer === "function") {
        const bytes = new Uint8Array(await blob.arrayBuffer());
        onProgress?.(bytes.byteLength, total ?? bytes.byteLength);
        return bytes;
    }
    if (typeof FileReader === "function") {
        const bytes = await new Promise<Uint8Array>((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
            reader.onerror = () => reject(reader.error ?? new Error("binary response unavailable"));
            reader.readAsArrayBuffer(blob);
        });
        onProgress?.(bytes.byteLength, total ?? bytes.byteLength);
        return bytes;
    }
    throw new Error("binary response unavailable");
}

function binaryResponse(response: Response, bytes: Uint8Array): BinaryResponse {
    const mimeType = normalizeMimeType(response.headers.get("content-type"));
    const result = {
        bytes,
        mimeType,
        headers: response.headers,
        status: response.status,
    };
    Object.defineProperty(result, "blob", {
        enumerable: true,
        configurable: true,
        get() {
            return new Blob([bytes as unknown as BlobPart], { type: mimeType });
        },
    });
    return result as BinaryResponse;
}

export async function requestBytes(
    path: string,
    options: BinaryRequestOptions = {},
): Promise<BinaryResponse> {
    const headers = new Headers(options.headers);

    const send = async (): Promise<Response> => {
        try {
            const adapter = platform();
            return await adapter.fetch(`${adapter.apiBase}${path}`, {
                method: "GET",
                headers: authorization(headers),
            });
        } catch (error) {
            throw new ApiError(0, "network", networkMessage(error));
        }
    };

    let response = await send();
    if (
        response.status === 401 &&
        (options["closeSession"] ?? true) &&
        currentToken !== null
    ) {
        const renewed = await renewSession();
        if (renewed !== null) {
            response = await send();
        }
    }

    if (!response.ok && response.status !== 304) {
        const body = readBody(await response.text());
        throw responseError(response, body, options["closeSession"] ?? true);
    }

    if (response.status === 304) {
        return binaryResponse(response, new Uint8Array(0));
    }
    return binaryResponse(response, await readResponseBytes(response, options.onProgress));
}

export type Health = {
    status: string;
    version: string;
    uptime_seconds: number;
    databases: { harness: number; rag: number };
};

export async function health(): Promise<Health> {
    let response: Response;
    try {
        const adapter = platform();
        response = await adapter.fetch(`${adapter.apiBase}/healthz`, {
            headers: { accept: "application/json" },
        });
    } catch (error) {
        throw new ApiError(0, "network", networkMessage(error));
    }
    if (!response.ok) {
        throw new ApiError(response.status, "healthz", translate("client.healthError", { status: response.status }));
    }
    return (await response.json()) as Health;
}
