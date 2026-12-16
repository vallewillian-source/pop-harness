import { describe, expect, it, vi } from "vitest";
import { ModuleError, type ModuleRequest } from "./contract";
import {
    moduleRequestPath,
    sendModuleRequest,
    validateModuleRequestHeaders,
} from "./request";

const ORIGIN = "http://localhost:3000";
const API = "/v1/sample-mod/";

function fakeResponse(status: number, body: unknown, etag?: string): Response {
    const headers = new Headers({ "content-type": "application/json" });
    if (etag !== undefined) headers.set("etag", etag);
    return {
        status,
        ok: status >= 200 && status < 300,
        headers,
        text: async () => (body === undefined ? "" : JSON.stringify(body)),
    } as unknown as Response;
}

describe("moduleRequestPath", () => {
    it("accepts a path below the api prefix", () => {
        expect(moduleRequestPath(API, "/v1/sample-mod/items?limit=2", ORIGIN)).toBe(
            "/v1/sample-mod/items?limit=2",
        );
    });

    it("refuses traversal above the api prefix", () => {
        expect(() => moduleRequestPath(API, "/v1/sample-mod/../auth/me", ORIGIN)).toThrowError(
            new ModuleError("path_denied"),
        );
        expect(() =>
            moduleRequestPath(API, "/v1/sample-mod/%2e%2e/auth/me", ORIGIN),
        ).toThrowError(new ModuleError("path_denied"));
        expect(() =>
            moduleRequestPath(API, "/v1/sample-mod/%2e%2e%2fauth/me", ORIGIN),
        ).toThrowError(new ModuleError("path_denied"));
    });

    it("refuses paths outside the api prefix", () => {
        expect(() => moduleRequestPath(API, "/v1/other-mod/items", ORIGIN)).toThrowError(
            new ModuleError("path_denied"),
        );
        expect(() => moduleRequestPath(API, "/admin/v1/orgs", ORIGIN)).toThrowError(
            new ModuleError("path_denied"),
        );
        expect(() => moduleRequestPath(API, "/v1/sample-mod", ORIGIN)).toThrowError(
            new ModuleError("path_denied"),
        );
    });

    it("refuses foreign origins and scheme-relative paths", () => {
        expect(() =>
            moduleRequestPath(API, "https://evil.example/v1/sample-mod/items", ORIGIN),
        ).toThrowError(new ModuleError("path_denied"));
        expect(() =>
            moduleRequestPath(API, "//evil.example/v1/sample-mod/items", ORIGIN),
        ).toThrowError(new ModuleError("path_denied"));
    });

    it("refuses relative, backslash and fragment paths", () => {
        for (const path of ["items", "/v1/sample-mod\\items", "/v1/sample-mod/items#frag"]) {
            expect(() => moduleRequestPath(API, path, ORIGIN)).toThrowError(
                new ModuleError("path_denied"),
            );
        }
    });
});

describe("validateModuleRequestHeaders", () => {
    function request(extra: Partial<ModuleRequest>): ModuleRequest {
        return { method: "GET", path: "/v1/sample-mod/items", ...extra };
    }

    it("passes only if-match and idempotency-key", () => {
        expect(
            validateModuleRequestHeaders(
                request({ ifMatch: '"v3"', headers: { "Idempotency-Key": "k-1" } }),
            ),
        ).toEqual({ "if-match": '"v3"', "idempotency-key": "k-1" });
    });

    it("refuses authorization and unknown headers", () => {
        const deniedHeaders: Record<string, string>[] = [
            { authorization: "Bearer x" },
            { cookie: "a=b" },
            { "content-type": "text/plain" },
            { "x-custom": "1" },
        ];
        for (const headers of deniedHeaders) {
            expect(() => validateModuleRequestHeaders(request({ headers }))).toThrowError(
                new ModuleError("header_denied"),
            );
        }
    });

    it("refuses duplicates and header injection", () => {
        expect(() =>
            validateModuleRequestHeaders(request({ ifMatch: "a", headers: { "IF-MATCH": "b" } })),
        ).toThrowError(new ModuleError("header_denied"));
        expect(() =>
            validateModuleRequestHeaders(request({ ifMatch: "a\r\nx-injected: 1" })),
        ).toThrowError(new ModuleError("header_denied"));
    });
});

describe("sendModuleRequest", () => {
    const base: ModuleRequest = { method: "GET", path: "/v1/sample-mod/items" };

    it("refuses a missing bearer without calling fetch", async () => {
        const fetcher = vi.fn(async () => fakeResponse(200, {}));
        await expect(
            sendModuleRequest(
                { api: API, getBearer: () => null, fetcher, origin: ORIGIN },
                base,
            ),
        ).rejects.toEqual(new ModuleError("missing_bearer"));
        expect(fetcher).not.toHaveBeenCalled();
    });

    it("refuses non-allowlisted methods", async () => {
        const fetcher = vi.fn(async () => fakeResponse(200, {}));
        for (const method of ["OPTIONS", "HEAD", "TRACE", "CONNECT"]) {
            await expect(
                sendModuleRequest(
                    { api: API, getBearer: () => "tok", fetcher, origin: ORIGIN },
                    { ...base, method: method as ModuleRequest["method"] },
                ),
            ).rejects.toEqual(new ModuleError("method_denied"));
        }
        expect(fetcher).not.toHaveBeenCalled();
    });

    it("sends the bearer, the allowlisted headers and returns etag", async () => {
        const fetcher = vi.fn(async () => fakeResponse(200, { items: [1] }, '"v9"'));
        const result = await sendModuleRequest(
            { api: API, getBearer: () => "tok-1", fetcher, origin: ORIGIN },
            {
                method: "PATCH",
                path: "/v1/sample-mod/items/1",
                body: { name: "x" },
                ifMatch: '"v8"',
                idempotencyKey: "k-9",
            },
        );
        expect(result).toEqual({ status: 200, body: { items: [1] }, etag: '"v9"' });
        const init = (
            fetcher.mock.calls[0] as unknown as [string, RequestInit] | undefined
        )?.[1] as RequestInit;
        const headers = new Headers(init.headers);
        expect(headers.get("authorization")).toBe("Bearer tok-1");
        expect(headers.get("if-match")).toBe('"v8"');
        expect(headers.get("idempotency-key")).toBe("k-9");
        expect(headers.get("content-type")).toBe("application/json");
        expect(init.credentials).toBe("same-origin");
    });

    it("refreshes exactly once and retries exactly once on 401", async () => {
        const fetcher = vi
            .fn()
            .mockResolvedValueOnce(fakeResponse(401, { code: "expired" }))
            .mockResolvedValueOnce(fakeResponse(200, { ok: true }));
        let bearer: string | null = "tok-old";
        const refreshForTab = vi.fn(async (): Promise<string | null> => {
            bearer = "tok-new";
            return bearer;
        });
        const result = await sendModuleRequest(
            { api: API, getBearer: () => bearer, refreshForTab, fetcher, origin: ORIGIN },
            base,
        );
        expect(result.status).toBe(200);
        expect(refreshForTab).toHaveBeenCalledTimes(1);
        expect(fetcher).toHaveBeenCalledTimes(2);
        const retryInit = (
            fetcher.mock.calls[1] as unknown as [string, RequestInit] | undefined
        )?.[1] as RequestInit;
        expect(new Headers(retryInit.headers).get("authorization")).toBe("Bearer tok-new");
    });

    it("returns the first 401 when refresh yields no token", async () => {
        const fetcher = vi.fn(async () => fakeResponse(401, { code: "expired" }));
        const refreshForTab = vi.fn(async (): Promise<string | null> => null);
        const result = await sendModuleRequest(
            { api: API, getBearer: () => "tok-old", refreshForTab, fetcher, origin: ORIGIN },
            base,
        );
        expect(result.status).toBe(401);
        expect(fetcher).toHaveBeenCalledTimes(1);
    });

    it("stops after one retry when the retry is also 401", async () => {
        const fetcher = vi.fn(async () => fakeResponse(401, { code: "expired" }));
        const refreshForTab = vi.fn(async (): Promise<string | null> => "tok-new");
        const result = await sendModuleRequest(
            { api: API, getBearer: () => "tok-old", refreshForTab, fetcher, origin: ORIGIN },
            base,
        );
        expect(result.status).toBe(401);
        expect(refreshForTab).toHaveBeenCalledTimes(1);
        expect(fetcher).toHaveBeenCalledTimes(2);
    });

    it("bounds the timeout", async () => {
        const fetcher = vi.fn(
            (_input: string, init?: RequestInit) =>
                new Promise<Response>((_resolve, reject) => {
                    init?.signal?.addEventListener("abort", () => {
                        reject(new DOMException("aborted", "AbortError"));
                    });
                }),
        );
        await expect(
            sendModuleRequest(
                { api: API, getBearer: () => "tok", fetcher, origin: ORIGIN },
                { ...base, timeoutMs: 20 },
            ),
        ).rejects.toMatchObject({ name: "AbortError" });
    });

    it("rejects an invalid timeout value", async () => {
        const fetcher = vi.fn(async () => fakeResponse(200, {}));
        await expect(
            sendModuleRequest(
                { api: API, getBearer: () => "tok", fetcher, origin: ORIGIN },
                { ...base, timeoutMs: -5 },
            ),
        ).rejects.toEqual(new ModuleError("invalid_timeout"));
        expect(fetcher).not.toHaveBeenCalled();
    });
});
