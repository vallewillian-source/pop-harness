import { describe, expect, it, vi } from "vitest";
import type { InvokeApi } from "./invoke.js";
import {
    APP_ORIGIN_GLOBAL,
    PAGE_READY_COMMAND,
    REPORT_PAGE_READY_GLOBAL,
    SERVER_ORIGIN_GLOBAL,
    TAURI_APP_ORIGIN,
    WINDOWS_APP_ORIGIN,
    installBridges,
    isAppOrigin,
    normalizeServerOrigin,
    renderBridgeInitScript,
} from "./init.js";
import type { BridgeWindow } from "./init.js";

function fakeApi(calls: Array<[string, Record<string, unknown> | undefined]> = []): InvokeApi {
    return {
        invoke: (cmd, args) => {
            calls.push([cmd, args]);
            return Promise.resolve(null);
        },
        listen: () => Promise.resolve(() => undefined),
    };
}

function fakeWindow(origin: string): BridgeWindow {
    return { location: { origin } };
}

const LOCAL_ORIGINS = [TAURI_APP_ORIGIN, WINDOWS_APP_ORIGIN];

describe("isAppOrigin", () => {
    it("uses the shared local origins file", () => {
        expect(TAURI_APP_ORIGIN).toBe("tauri://localhost");
        expect(WINDOWS_APP_ORIGIN).toBe("http://tauri.localhost");
        expect(isAppOrigin(TAURI_APP_ORIGIN)).toBe(true);
        expect(isAppOrigin(WINDOWS_APP_ORIGIN)).toBe(true);
    });

    it("rejects look-alike hosts and schemes", () => {
        for (const origin of [
            "tauri://localhost.evil.test",
            "tauri://localhost:8080",
            "tauri://user:pass@localhost",
            "http://tauri.localhost.evil.test",
            "https://tauri.localhost",
            "http://tauri.localhost:43124",
            "http://localhost",
            "http://evil.tauri.localhost",
            "http://tauri.localhost@evil.test",
        ]) {
            expect(isAppOrigin(origin), origin).toBe(false);
        }
    });

    it("honors the injected app origin when present", () => {
        expect(isAppOrigin(WINDOWS_APP_ORIGIN, WINDOWS_APP_ORIGIN)).toBe(true);
        expect(isAppOrigin(TAURI_APP_ORIGIN, TAURI_APP_ORIGIN)).toBe(true);
        expect(isAppOrigin(TAURI_APP_ORIGIN, WINDOWS_APP_ORIGIN)).toBe(false);
        expect(isAppOrigin(WINDOWS_APP_ORIGIN, TAURI_APP_ORIGIN)).toBe(false);
        expect(isAppOrigin(TAURI_APP_ORIGIN, null)).toBe(false);
        expect(isAppOrigin(TAURI_APP_ORIGIN, 42)).toBe(false);
        expect(isAppOrigin(WINDOWS_APP_ORIGIN, "http://evil.test")).toBe(false);
    });
});

describe("installBridges", () => {
    it("defines only desktop on both local app origins", () => {
        for (const origin of LOCAL_ORIGINS) {
            const win = fakeWindow(origin);
            const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
            expect(installed).toEqual({ desktop: true, consoleHost: false });
            expect(win.desktop).toBeDefined();
            expect(win.desktop?.getServer).toBeTypeOf("function");
            expect(win.consoleHost).toBeUndefined();
        }
    });

    it("accepts only the injected origin when it is provided", () => {
        const matching = fakeWindow(WINDOWS_APP_ORIGIN);
        expect(
            installBridges(
                matching,
                fakeApi(),
                "http://127.0.0.1:7480",
                WINDOWS_APP_ORIGIN,
                false,
            ),
        ).toEqual({ desktop: true, consoleHost: false });
        const mismatched = fakeWindow(TAURI_APP_ORIGIN);
        expect(
            installBridges(
                mismatched,
                fakeApi(),
                "http://127.0.0.1:7480",
                WINDOWS_APP_ORIGIN,
                false,
            ),
        ).toEqual({ desktop: false, consoleHost: false });
        expect(mismatched.desktop).toBeUndefined();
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

    it("reports page ready only when the flag is enabled on the server origin", () => {
        const calls: Array<[string, Record<string, unknown> | undefined]> = [];
        const win = fakeWindow("http://127.0.0.1:7480");
        installBridges(win, fakeApi(calls), "http://127.0.0.1:7480", WINDOWS_APP_ORIGIN, true);
        expect(calls).toEqual([[PAGE_READY_COMMAND, {}]]);
        expect(PAGE_READY_COMMAND).toBe("console_host_page_ready");
    });

    it("does not report page ready without the flag or on other origins", () => {
        const calls: Array<[string, Record<string, unknown> | undefined]> = [];
        installBridges(
            fakeWindow("http://127.0.0.1:7480"),
            fakeApi(calls),
            "http://127.0.0.1:7480",
            TAURI_APP_ORIGIN,
            false,
        );
        const local = fakeWindow(TAURI_APP_ORIGIN);
        installBridges(local, fakeApi(calls), "http://127.0.0.1:7480", TAURI_APP_ORIGIN, true);
        installBridges(fakeWindow("https://evil.test"), fakeApi(calls), "http://127.0.0.1:7480");
        expect(calls).toEqual([]);
        expect(local.desktop).toBeDefined();
    });

    it("accepts a configured server origin with a trailing slash", () => {
        const win = fakeWindow("http://127.0.0.1:7480");
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480/");
        expect(installed.consoleHost).toBe(true);
        expect(win.consoleHost).toBeDefined();
    });

    it("defines no globals on other origins", () => {
        for (const origin of [
            "https://example.test",
            "tauri://localhost.evil.test",
            "http://tauri.localhost.evil.test",
            "https://tauri.localhost",
            "http://tauri.localhost:43124",
        ]) {
            const win = fakeWindow(origin);
            const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
            expect(installed, origin).toEqual({ desktop: false, consoleHost: false });
            expect(win.desktop, origin).toBeUndefined();
            expect(win.consoleHost, origin).toBeUndefined();
        }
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

    it("exposes nothing when the location origin is missing", () => {
        const win = { location: {} } as unknown as BridgeWindow;
        const installed = installBridges(win, fakeApi(), "http://127.0.0.1:7480");
        expect(installed).toEqual({ desktop: false, consoleHost: false });
        expect(win.desktop).toBeUndefined();
        expect(win.consoleHost).toBeUndefined();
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
    it("prefixes the bundle with app origin, server origin and ready flag", () => {
        const script = renderBridgeInitScript(
            WINDOWS_APP_ORIGIN,
            "http://127.0.0.1:7480",
            true,
            "BUNDLE_SOURCE",
        );
        expect(script).toBe(
            `window.${APP_ORIGIN_GLOBAL}="http://tauri.localhost";\n` +
                `window.${SERVER_ORIGIN_GLOBAL}="http://127.0.0.1:7480";\n` +
                `window.${REPORT_PAGE_READY_GLOBAL}=true;\nBUNDLE_SOURCE`,
        );
        expect(APP_ORIGIN_GLOBAL).toBe("__POPH_APP_ORIGIN__");
        expect(SERVER_ORIGIN_GLOBAL).toBe("__POPH_SERVER_ORIGIN__");
        expect(REPORT_PAGE_READY_GLOBAL).toBe("__POPH_REPORT_PAGE_READY__");
    });

    it("renders a null server origin and disabled ready flag", () => {
        expect(renderBridgeInitScript(TAURI_APP_ORIGIN, null, false, "BUNDLE_SOURCE")).toBe(
            `window.${APP_ORIGIN_GLOBAL}="tauri://localhost";\n` +
                `window.${SERVER_ORIGIN_GLOBAL}=null;\n` +
                `window.${REPORT_PAGE_READY_GLOBAL}=false;\nBUNDLE_SOURCE`,
        );
    });

    it("escapes origins that need JSON encoding", () => {
        const script = renderBridgeInitScript(
            TAURI_APP_ORIGIN,
            'http://x.test/"quoted"',
            false,
            "BUNDLE_SOURCE",
        );
        expect(script).toContain('window.__POPH_SERVER_ORIGIN__="http://x.test/\\"quoted\\"";');
    });
});

describe("bundle flag helpers", () => {
    it("invokes the ready command through the provided api without rejecting", async () => {
        const invoke = vi.fn(() => Promise.reject(new Error("unavailable")));
        const api: InvokeApi = {
            invoke,
            listen: () => Promise.resolve(() => undefined),
        };
        const win = fakeWindow("http://127.0.0.1:7480");
        installBridges(win, api, "http://127.0.0.1:7480", WINDOWS_APP_ORIGIN, true);
        await Promise.resolve();
        expect(invoke).toHaveBeenCalledWith(PAGE_READY_COMMAND, {});
    });
});
