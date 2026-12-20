import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, win32 } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { APP_CONTENT_SECURITY_POLICY } from "./constants.js";
import {
    APP_RESPONSE_HEADERS,
    createAppProtocolHandler,
    isAppOrigin,
    isInsideRoot,
    resolveAppAsset,
} from "./protocol-app.js";

const tempDirs: string[] = [];

function makeFixture(): { root: string; outside: string } {
    const base = mkdtempSync(join(tmpdir(), "poph-protocol-"));
    tempDirs.push(base);
    const root = join(base, "renderer");
    const outside = join(base, "secret.txt");
    mkdirSync(join(root, "assets"), { recursive: true });
    writeFileSync(join(root, "connect.html"), "<!doctype html><title>connect</title>", "utf8");
    writeFileSync(join(root, "offline.html"), "<!doctype html><title>offline</title>", "utf8");
    writeFileSync(join(root, "setup.html"), "<!doctype html><title>setup</title>", "utf8");
    writeFileSync(join(root, "local-server.html"), "<!doctype html><title>local</title>", "utf8");
    writeFileSync(join(root, "assets", "app.js"), "console.log('ok');", "utf8");
    writeFileSync(join(root, "assets", "styles.css"), "body{}", "utf8");
    writeFileSync(join(root, "data.json"), '{"ok":true}', "utf8");
    writeFileSync(join(root, "icon.svg"), "<svg></svg>", "utf8");
    writeFileSync(outside, "top secret", "utf8");
    return { root, outside };
}

function fakeRequest(url: string, method = "GET"): Request {
    return { url, method } as unknown as Request;
}

afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
        rmSync(dir, { recursive: true, force: true });
    }
});

describe("resolveAppAsset", () => {
    it("resolves bundled pages and assets", () => {
        const { root } = makeFixture();
        expect(resolveAppAsset("app://local/connect.html", root)).toEqual({
            ok: true,
            filePath: join(root, "connect.html"),
            contentType: "text/html; charset=utf-8",
        });
        const script = resolveAppAsset("app://local/assets/app.js", root);
        expect(script.ok).toBe(true);
        if (script.ok) {
            expect(script.contentType).toBe("text/javascript; charset=utf-8");
        }
        const css = resolveAppAsset("app://local/assets/styles.css", root);
        expect(css.ok).toBe(true);
        if (css.ok) {
            expect(css.contentType).toBe("text/css; charset=utf-8");
        }
        const json = resolveAppAsset("app://local/data.json", root);
        expect(json.ok).toBe(true);
        if (json.ok) {
            expect(json.contentType).toBe("application/json; charset=utf-8");
        }
        const svg = resolveAppAsset("app://local/icon.svg", root);
        expect(svg.ok).toBe(true);
        if (svg.ok) {
            expect(svg.contentType).toBe("image/svg+xml");
        }
    });

    it("allows query strings on bundled files", () => {
        const { root } = makeFixture();
        const resolved = resolveAppAsset("app://local/connect.html?v=1", root);
        expect(resolved.ok).toBe(true);
    });

    it.each([
        "app://local/../secret.txt",
        "app://local/assets/../../secret.txt",
        "app://local/%2e%2e/secret.txt",
        "app://local/%2E%2E/secret.txt",
        "app://local/assets/%2e%2e/%2e%2e/secret.txt",
        "app://local/assets/..%2f..%2fsecret.txt",
        "app://local/assets/..%5c..%5csecret.txt",
        "app://local/%00connect.html",
        "app://local/connect.html%00",
        "app://local//etc/passwd",
        "app://local/%2fetc/passwd",
        "app://other/connect.html",
        "app://local.evil/connect.html",
        "app://local/",
        "app://local/assets",
        "app://local/missing.html",
        "app://local/D:/outside.txt",
        "app://local/C:outside.txt",
        "not a url",
    ])("refuses %s", (url) => {
        const { root } = makeFixture();
        expect(resolveAppAsset(url, root).ok).toBe(false);
    });

    it("refuses a symlink pointing outside the renderer root", () => {
        const { root, outside } = makeFixture();
        try {
            symlinkSync(outside, join(root, "leak.txt"));
        } catch {
            return;
        }
        expect(resolveAppAsset("app://local/leak.txt", root).ok).toBe(false);
    });
});

describe("isInsideRoot", () => {
    const winFlavor = {
        relative: win32.relative,
        sep: win32.sep,
        isAbsolute: win32.isAbsolute,
    };

    it("rejects a win32 cross-volume candidate", () => {
        expect(isInsideRoot("C:\\app\\renderer", "D:\\outside.txt", winFlavor)).toBe(false);
        expect(isInsideRoot("C:\\app\\renderer", "C:\\app\\renderer\\assets\\app.js", winFlavor)).toBe(true);
        expect(isInsideRoot("C:\\app\\renderer", "C:\\app\\renderer-evil\\app.js", winFlavor)).toBe(false);
        expect(isInsideRoot("C:\\app\\renderer", "C:\\app\\renderer\\..\\secret.txt", winFlavor)).toBe(false);
        expect(isInsideRoot("C:\\app\\renderer", "C:\\app\\renderer", winFlavor)).toBe(false);
        expect(isInsideRoot("C:\\app\\renderer", "\\\\server\\share\\file.txt", winFlavor)).toBe(false);
    });

    it("checks POSIX containment", () => {
        expect(isInsideRoot("/app/renderer", "/app/renderer/assets/app.js")).toBe(true);
        expect(isInsideRoot("/app/renderer", "/app/secret.txt")).toBe(false);
        expect(isInsideRoot("/app/renderer", "/app/renderer")).toBe(false);
    });
});

describe("createAppProtocolHandler", () => {
    it("serves a bundled page with the strict CSP and security headers", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        const response = await handler(fakeRequest("app://local/connect.html"));
        expect(response.status).toBe(200);
        expect(await response.text()).toContain("<title>connect</title>");
        expect(response.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
        expect(response.headers.get("Content-Security-Policy")).toBe(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'",
        );
        expect(response.headers.get("X-Content-Type-Options")).toBe("nosniff");
        expect(response.headers.get("Referrer-Policy")).toBe("no-referrer");
        expect(response.headers.get("Cache-Control")).toBe("no-store");
        expect(APP_RESPONSE_HEADERS["Content-Security-Policy"]).toBe(APP_CONTENT_SECURITY_POLICY);
    });

    it("serves offline.html", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        const response = await handler(fakeRequest("app://local/offline.html"));
        expect(response.status).toBe(200);
        expect(await response.text()).toContain("<title>offline</title>");
    });

    it("serves setup.html and local-server.html under the strict CSP", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        for (const [page, title] of [
            ["setup.html", "<title>setup</title>"],
            ["local-server.html", "<title>local</title>"],
        ]) {
            const response = await handler(fakeRequest(`app://local/${page}`));
            expect(response.status).toBe(200);
            expect(await response.text()).toContain(title);
            expect(response.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
            expect(response.headers.get("Cache-Control")).toBe("no-store");
        }
    });

    it("returns 404 with CSP on path traversal and unknown files", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        const traversal = await handler(fakeRequest("app://local/%2e%2e/secret.txt"));
        expect(traversal.status).toBeGreaterThanOrEqual(400);
        expect(await traversal.text()).not.toContain("top secret");
        expect(traversal.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
        const missing = await handler(fakeRequest("app://local/nope.html"));
        expect(missing.status).toBe(404);
        expect(missing.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
    });

    it("returns 405 for non-GET methods with CSP", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        const response = await handler(fakeRequest("app://local/connect.html", "POST"));
        expect(response.status).toBe(405);
        expect(response.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
        expect(response.headers.get("Allow")).toBe("GET, HEAD");
    });

    it("supports HEAD without a body", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root);
        const response = await handler(fakeRequest("app://local/connect.html", "HEAD"));
        expect(response.status).toBe(200);
        expect(response.body).toBeNull();
        expect(Number(response.headers.get("Content-Length"))).toBeGreaterThan(0);
        expect(response.headers.get("Content-Security-Policy")).toBe(APP_CONTENT_SECURITY_POLICY);
    });

    it("returns 404 when reading the file fails", async () => {
        const { root } = makeFixture();
        const handler = createAppProtocolHandler(root, () => {
            throw new Error("read failed");
        });
        const response = await handler(fakeRequest("app://local/connect.html"));
        expect(response.status).toBe(404);
    });
});

describe("isAppOrigin", () => {
    it.each(["app://local/connect.html", "app://local/offline.html", "app://local/assets/app.js"])(
        "accepts %s",
        (url) => {
            expect(isAppOrigin(url)).toBe(true);
        },
    );

    it.each(["app://other/connect.html", "app://local.evil/x", "https://local/connect.html", "not a url"])(
        "rejects %s",
        (url) => {
            expect(isAppOrigin(url)).toBe(false);
        },
    );
});
