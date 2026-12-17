const REQUEST_TIMEOUT_MS = 60_000;

export class ApiError extends Error {
    readonly status: number;
    readonly code: string;
    readonly details: unknown;

    constructor(status: number, code: string, message: string, details: unknown) {
        super(message);
        this.name = "ApiError";
        this.status = status;
        this.code = code;
        this.details = details;
    }
}

interface ErrorBody {
    code?: unknown;
    message?: unknown;
    details?: unknown;
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

export class ApiClient {
    readonly baseUrl: string;

    constructor(baseUrl: string) {
        const trimmed = baseUrl.trim().replace(/\/+$/, "");
        const parsed = new URL(trimmed);
        if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
            throw new Error(`api base url must use http or https: ${baseUrl}`);
        }
        this.baseUrl = trimmed;
    }

    async request<T>(method: string, path: string, token?: string, body?: unknown): Promise<T> {
        const suffix = path.startsWith("/") ? path : `/${path}`;
        const headers: Record<string, string> = { accept: "application/json" };
        if (token !== undefined && token !== "") {
            headers.authorization = `Bearer ${token}`;
        }
        const init: RequestInit = {
            method: method.toUpperCase(),
            headers,
            signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
        };
        if (body !== undefined) {
            headers["content-type"] = "application/json";
            init.body = JSON.stringify(body);
        }
        let response: Response;
        try {
            response = await fetch(`${this.baseUrl}${suffix}`, init);
        } catch (error) {
            const reason = error instanceof Error ? error.message : String(error);
            throw new ApiError(0, "request_failed", `${method.toUpperCase()} ${suffix} failed: ${reason}`, null);
        }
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
            const errorBody: ErrorBody = isRecord(parsed) ? parsed : {};
            const code = typeof errorBody.code === "string" && errorBody.code !== "" ? errorBody.code : `http_${response.status}`;
            const message =
                typeof errorBody.message === "string" && errorBody.message !== ""
                    ? errorBody.message
                    : `${method.toUpperCase()} ${suffix} answered HTTP ${response.status}`;
            throw new ApiError(response.status, code, message, errorBody.details ?? null);
        }
        return parsed as T;
    }
}
