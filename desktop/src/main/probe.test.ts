import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { afterEach, describe, expect, it } from "vitest";
import { classifyProbeError, loginUrlOrigin, probeServer, type ProbeFetch, type ProbeRequestInit } from "./probe.js";

type ResponseSpec = { status: number; body: string } | Error;

function scriptedFetch(responses: ResponseSpec[], seen: Array<{ url: string; init: ProbeRequestInit }> = []): ProbeFetch {
    return async (url, init) => {
        seen.push({ url, init });
        const next = responses.shift();
        if (next === undefined) {
            throw new Error("unexpected fetch");
        }
        if (next instanceof Error) {
            throw next;
        }
        return { status: next.status, text: async () => next.body };
    };
}

describe("probeServer", () => {
    it("rejects an invalid origin without fetching", async () => {
        let calls = 0;
        const fetch: ProbeFetch = async () => {
            calls += 1;
            return { status: 200, text: async () => "" };
        };
        expect(await probeServer("not-an-origin", { fetch })).toEqual({ ok: false, code: "invalid_address" });
        expect(await probeServer("http://127.0.0.1:43123/path", { fetch })).toEqual({ ok: false, code: "invalid_address" });
        expect(calls).toBe(0);
    });

    it("accepts a Harness server and returns product name and login url", async () => {
        const seen: Array<{ url: string; init: ProbeRequestInit }> = [];
        const fetch = scriptedFetch(
            [
                { status: 200, body: "ok" },
                { status: 200, body: JSON.stringify({ product_name: "POP Harness", login_url: "https://auth.example.com/login?return=x" }) },
            ],
            seen,
        );
        const result = await probeServer("https://harness.example.com", { fetch });
        expect(result).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "https://auth.example.com/login?return=x",
        });
        expect(seen.map((entry) => entry.url)).toEqual([
            "https://harness.example.com/healthz",
            "https://harness.example.com/admin/v1/ui-config",
        ]);
        for (const entry of seen) {
            expect(entry.init.method).toBe("GET");
            expect(entry.init.credentials).toBe("omit");
            expect(entry.init.redirect).toBe("manual");
            expect(entry.init.cache).toBe("no-store");
            expect(entry.init.signal).toBeInstanceOf(AbortSignal);
        }
    });

    it("defaults loginUrl to empty when ui-config omits it", async () => {
        const fetch = scriptedFetch([
            { status: 200, body: "ok" },
            { status: 200, body: JSON.stringify({ product_name: "Console" }) },
        ]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({
            ok: true,
            productName: "Console",
            loginUrl: "",
        });
    });

    it("returns not_harness when healthz is not 200", async () => {
        const fetch = scriptedFetch([{ status: 404, body: "missing" }]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "not_harness" });
    });

    it("returns not_harness when ui-config is not 200", async () => {
        const fetch = scriptedFetch([
            { status: 200, body: "ok" },
            { status: 404, body: "missing" },
        ]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "not_harness" });
    });

    it("returns not_harness when ui-config is not JSON", async () => {
        const fetch = scriptedFetch([
            { status: 200, body: "ok" },
            { status: 200, body: "<html>hello</html>" },
        ]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "not_harness" });
    });

    it.each([
        ["non-object json", "[]"],
        ["missing product_name", JSON.stringify({ login_url: "" })],
        ["numeric product_name", JSON.stringify({ product_name: 42 })],
        ["null product_name", JSON.stringify({ product_name: null })],
    ])("returns invalid_response for ui-config %s", async (_name, body) => {
        const fetch = scriptedFetch([
            { status: 200, body: "ok" },
            { status: 200, body },
        ]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "invalid_response" });
    });

    it("maps connection refused to unreachable", async () => {
        const error = Object.assign(new TypeError("fetch failed"), { cause: Object.assign(new Error("refused"), { code: "ECONNREFUSED" }) });
        const fetch = scriptedFetch([error]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "unreachable" });
    });

    it("maps certificate errors to tls_error", async () => {
        const error = Object.assign(new Error("request failed"), { code: "CERT_HAS_EXPIRED" });
        const fetch = scriptedFetch([error]);
        expect(await probeServer("https://harness.example.com", { fetch })).toEqual({ ok: false, code: "tls_error" });
    });

    it("maps Chromium certificate messages without an error code to tls_error", async () => {
        const fetch = scriptedFetch([new Error("net::ERR_CERT_AUTHORITY_INVALID")]);
        expect(await probeServer("https://harness.example.com", { fetch })).toEqual({ ok: false, code: "tls_error" });
        const nested = scriptedFetch([
            Object.assign(new TypeError("fetch failed"), {
                cause: new Error("net::ERR_CERT_DATE_INVALID"),
            }),
        ]);
        expect(await probeServer("https://harness.example.com", { fetch: nested })).toEqual({
            ok: false,
            code: "tls_error",
        });
        const ssl = scriptedFetch([new Error("net::ERR_SSL_PROTOCOL_ERROR")]);
        expect(await probeServer("https://harness.example.com", { fetch: ssl })).toEqual({
            ok: false,
            code: "tls_error",
        });
    });

    it("maps a hanging request to timeout", async () => {
        const fetch: ProbeFetch = (_url, init) =>
            new Promise((_resolve, reject) => {
                init.signal.addEventListener("abort", () => {
                    reject(Object.assign(new Error("aborted"), { name: "AbortError" }));
                });
            });
        expect(await probeServer("http://127.0.0.1:43123", { fetch, timeoutMs: 25 })).toEqual({
            ok: false,
            code: "timeout",
        });
    });

    it("maps a failure on the second request", async () => {
        const fetch = scriptedFetch([
            { status: 200, body: "ok" },
            Object.assign(new Error("reset"), { code: "ECONNRESET" }),
        ]);
        expect(await probeServer("http://127.0.0.1:43123", { fetch })).toEqual({ ok: false, code: "unreachable" });
    });
});

describe("live local HTTP server", () => {
    let server: ReturnType<typeof createServer> | null = null;

    afterEach(async () => {
        if (server !== null) {
            server.closeAllConnections();
            await new Promise<void>((resolve) => server!.close(() => resolve()));
            server = null;
        }
    });

    it("probes a real server without sending cookies", async () => {
        let cookieHeader: string | undefined = "unset";
        server = createServer((request: IncomingMessage, response: ServerResponse) => {
            if (request.headers.cookie !== undefined) {
                cookieHeader = request.headers.cookie;
            }
            if (request.url === "/healthz") {
                response.writeHead(200, { "Content-Type": "text/plain" });
                response.end("ok");
                return;
            }
            if (request.url === "/admin/v1/ui-config") {
                response.writeHead(200, { "Content-Type": "application/json" });
                response.end(JSON.stringify({ product_name: "POP Harness", login_url: "" }));
                return;
            }
            response.writeHead(404);
            response.end("no");
        });
        await new Promise<void>((resolve) => server!.listen(0, "127.0.0.1", () => resolve()));
        const address = server.address();
        if (address === null || typeof address === "string") {
            throw new Error("unexpected address");
        }
        const origin = `http://127.0.0.1:${address.port}`;
        const liveFetch: ProbeFetch = (url, init) =>
            globalThis.fetch(url, {
                method: init.method,
                credentials: init.credentials,
                redirect: init.redirect,
                headers: init.headers,
                signal: init.signal,
            });
        const result = await probeServer(origin, { fetch: liveFetch, timeoutMs: 2000 });
        expect(result).toEqual({ ok: true, productName: "POP Harness", loginUrl: "" });
        expect(cookieHeader).toBe("unset");
    });

    it("times out a slow real server", async () => {
        server = createServer((_request: IncomingMessage, response: ServerResponse) => {
            setTimeout(() => {
                if (!response.writableEnded) {
                    response.writeHead(200);
                    response.end("late");
                }
            }, 500);
        });
        await new Promise<void>((resolve) => server!.listen(0, "127.0.0.1", () => resolve()));
        const address = server.address();
        if (address === null || typeof address === "string") {
            throw new Error("unexpected address");
        }
        const origin = `http://127.0.0.1:${address.port}`;
        const liveFetch: ProbeFetch = (url, init) =>
            globalThis.fetch(url, {
                method: init.method,
                credentials: init.credentials,
                redirect: init.redirect,
                headers: init.headers,
                signal: init.signal,
            });
        expect(await probeServer(origin, { fetch: liveFetch, timeoutMs: 40 })).toEqual({ ok: false, code: "timeout" });
    });
});

describe("classifyProbeError", () => {
    it("classifies timeout, tls and network errors", () => {
        expect(classifyProbeError(Object.assign(new Error("aborted"), { name: "AbortError" }))).toBe("timeout");
        expect(classifyProbeError({ code: "ETIMEDOUT" })).toBe("timeout");
        expect(classifyProbeError({ code: "ERR_TLS_CERT_ALTNAME_INVALID" })).toBe("tls_error");
        expect(classifyProbeError(new Error("self signed certificate"))).toBe("tls_error");
        expect(classifyProbeError(new Error("net::ERR_CERT_AUTHORITY_INVALID"))).toBe("tls_error");
        expect(classifyProbeError(new Error("net::ERR_SSL_PROTOCOL_ERROR"))).toBe("tls_error");
        expect(
            classifyProbeError(Object.assign(new TypeError("fetch failed"), { cause: { message: "net::ERR_CERT_REVOKED" } })),
        ).toBe("tls_error");
        expect(classifyProbeError({ cause: { code: "ENOTFOUND" } })).toBe("unreachable");
        expect(classifyProbeError(new Error("boom"))).toBe("unreachable");
    });
});

describe("loginUrlOrigin", () => {
    it.each([
        ["https://auth.example.com/login?return=%2F", "https://auth.example.com"],
        ["http://127.0.0.1:43124/v1/auth", "http://127.0.0.1:43124"],
        ["https://auth.example.com:8443/", "https://auth.example.com:8443"],
    ])("extracts the origin of %s", (input, expected) => {
        expect(loginUrlOrigin(input)).toBe(expected);
    });

    it.each(["", "   ", "/relative/login", "javascript:alert(1)", "ftp://auth.example.com", "https://user:pass@auth.example.com", "not a url"])(
        "rejects %p",
        (input) => {
            expect(loginUrlOrigin(input)).toBeNull();
        },
    );
});
