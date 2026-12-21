import { describe, expect, it } from "vitest";
import type { InvokeApi } from "./invoke.js";
import {
    SERVER_ORIGIN_GLOBAL,
    TAURI_APP_ORIGIN,
    WINDOWS_APP_ORIGIN,
    installBridges,
    isAppOrigin,
    normalizeServerOrigin,
    renderBridgeInitScript,
} from "./init.js";
import type { BridgeWindow } from "./init.js";

function fakeApi(): InvokeApi {
    return {
        invoke: () => Promise.resolve(null),
        listen: () => Promise.resolve(() => undefined),
    };
}

function fakeWindow(origin: string): BridgeWindow {
    return { location: { origin } };
}

describe("installBridges", () => {
    it("accepts the native and Windows app origins", () => {
        expect(TAURI_APP_ORIGIN).toBe("tauri://localhost");
        expect(WINDOWS_APP_ORIGIN).toBe("http://tauri.localhost");
        expect(isAppOrigin(TAURI_APP_ORIGIN)).toBe(true);
        expect(isAppOrigin(WINDOWS_APP_ORIGIN)).toBe(true);
        expect(isAppOrigin("http://tauri.localhost.evil.test")).toBe(false);
        expect(isAppOrigin("http://localhost.evil.test")).toBe(false);
    });

    it("defines only desktop on the app origin", () => {
        for (const origin of [TAURI_APP_ORIGIN, WINDOWS_APP_ORIGIN]) {
            const win = fakeWindow(origin);
            const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
            expect(installed).toEqual({ desktop: true, consoleHost: false });
            expect(win.desktop).toBeDefined();
            expect(win.desktop?.getServer).toBeTypeOf("function");
            expect(win.consoleHost).toBeUndefined();
        }
    });

    it("defines only consoleHost on the configured server origin", () => {
        const win = fakeWindow("http://127.0.0.1:7480");
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
        expect(installed).toEqual({ desktop: false, consoleHost: true });
        expect(win.consoleHost).toBeDefined();
        expect(win.consoleHost?.version).toBe(2);
        expect(Object.isFrozen(win.consoleHost)).toBe(true);
        expect(win.desktop).toBeUndefined();
    });

    it("accepts a configured server origin with a trailing slash", () => {
        const win = fakeWindow("http://127.0.0.1:7480");
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480/");
        expect(installed.consoleHost).toBe(true);
        expect(win.consoleHost).toBeDefined();
    });

    it("defines no globals on other origins", () => {
        const win = fakeWindow("https://example.test");
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
        expect(installed).toEqual({ desktop: false, consoleHost: false });
        expect(win.desktop).toBeUndefined();
        expect(win.consoleHost).toBeUndefined();
    });

    it("defines no consoleHost on a remote origin without a configured server origin", () => {
        for (const configured of [null, undefined, "", 42]) {
            const win = fakeWindow("http://127.0.0.1:7480");
            const installed = installBridges(win, fakeApi(), configured);
            expect(installed).toEqual({ desktop: false, consoleHost: false });
            expect(win.consoleHost).toBeUndefined();
            expect(win.desktop).toBeUndefined();
        }
    });

    it("does not define desktop on a near-miss app origin", () => {
        const win = fakeWindow("tauri://localhost.evil.test");
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
        expect(installed).toEqual({ desktop: false, consoleHost: false });
        expect(win.desktop).toBeUndefined();
    });
});

describe("normalizeServerOrigin", () => {
    it("normalizes configured origins and rejects non-strings", () => {
        expect(normalizeServerOrigin("http://127.0.0.1:7480/")).toBe("http://127.0.0.1:7480");
        expect(normalizeServerOrigin(" http://127.0.0.1:7480/path ")).toBe("http://127.0.0.1:7480");
        expect(normalizeServerOrigin(null)).toBeNull();
        expect(normalizeServerOrigin(undefined)).toBeNull();
        expect(normalizeServerOrigin("")).toBeNull();
        expect(normalizeServerOrigin(42)).toBeNull();
    });
});

describe("renderBridgeInitScript", () => {
    it("prefixes the bundle with the server origin as a JSON literal", () => {
        const script = renderBridgeInitScript("http://127.0.0.1:7480", "BUNDLE_SOURCE");
        expect(script).toBe(
            `window.${SERVER_ORIGIN_GLOBAL}="http://127.0.0.1:7480";\nBUNDLE_SOURCE`,
        );
        expect(SERVER_ORIGIN_GLOBAL).toBe("__POPH_SERVER_ORIGIN__");
    });

    it("renders a null server origin when none is configured", () => {
        expect(renderBridgeInitScript(null, "BUNDLE_SOURCE")).toBe(
            `window.${SERVER_ORIGIN_GLOBAL}=null;\nBUNDLE_SOURCE`,
        );
    });

    it("escapes origins that need JSON encoding", () => {
        const script = renderBridgeInitScript('http://x.test/"quoted"', "BUNDLE_SOURCE");
        expect(script.startsWith('window.__POPH_SERVER_ORIGIN__="http://x.test/\\"quoted\\"";')).toBe(
            true,
        );
    });
});
