import { describe, expect, it, vi } from "vitest";
import { createInvokeApi, requireInvokeApi, windowOrigin } from "./invoke.js";
import type { TauriInternals } from "./invoke.js";

function baseInternals(overrides: Partial<TauriInternals> = {}): TauriInternals {
    return {
        invoke: vi.fn((_cmd: string, _args?: Record<string, unknown>) =>
            Promise.resolve("result"),
        ),
        transformCallback: vi.fn((_callback: (event: unknown) => void) => 11),
        unregisterCallback: vi.fn(),
        metadata: { currentWebview: { label: "main" } },
        ...overrides,
    };
}

describe("createInvokeApi", () => {
    it("returns null when Tauri internals are absent", () => {
        expect(createInvokeApi({})).toBeNull();
    });

    it("forwards invoke with and without arguments", async () => {
        const internals = baseInternals();
        const api = createInvokeApi({ __TAURI_INTERNALS__: internals });
        expect(api).not.toBeNull();
        if (api === null) {
            throw new Error("expected an invoke api");
        }
        await expect(api.invoke("desktop_get_server")).resolves.toBe("result");
        expect(internals.invoke).toHaveBeenLastCalledWith("desktop_get_server");
        await expect(api.invoke("desktop_choose", { choice: "local" })).resolves.toBe("result");
        expect(internals.invoke).toHaveBeenLastCalledWith("desktop_choose", { choice: "local" });
    });

    it("registers event listeners for the current webview through the event plugin", async () => {
        const callbacks = new Map<number, (event: unknown) => void>();
        let nextCallback = 100;
        const invoke = vi.fn((cmd: string, args?: Record<string, unknown>) => {
            if (cmd === "plugin:event|listen") {
                return Promise.resolve(7);
            }
            void args;
            return Promise.resolve(null);
        });
        const transformCallback = vi.fn((callback: (event: unknown) => void) => {
            const id = nextCallback;
            nextCallback += 1;
            callbacks.set(id, callback);
            return id;
        });
        const unregisterCallback = vi.fn();
        const unregisterListener = vi.fn();
        const internals: TauriInternals = {
            invoke,
            transformCallback,
            unregisterCallback,
            metadata: { currentWebview: { label: "main" } },
        };
        const win = {
            __TAURI_INTERNALS__: internals,
            __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener },
        };
        const api = requireInvokeApi(win);
        const handler = vi.fn();
        const unlisten = await api.listen("console-host-activate", handler);

        expect(invoke).toHaveBeenCalledWith("plugin:event|listen", {
            event: "console-host-activate",
            target: { kind: "Webview", label: "main" },
            handler: 100,
        });
        callbacks.get(100)!({ event: "console-host-activate", id: 7, payload: "/inbox/1" });
        expect(handler).toHaveBeenCalledWith({ payload: "/inbox/1" });

        unlisten();
        unlisten();
        expect(unregisterListener).toHaveBeenCalledTimes(1);
        expect(unregisterListener).toHaveBeenCalledWith("console-host-activate", 7);
        expect(unregisterCallback).toHaveBeenCalledTimes(1);
        expect(unregisterCallback).toHaveBeenCalledWith(100);
        await Promise.resolve();
        expect(invoke).toHaveBeenCalledWith("plugin:event|unlisten", {
            event: "console-host-activate",
            eventId: 7,
        });
    });

    it("rejects listen when webview metadata are missing", async () => {
        const internals: TauriInternals = {
            invoke: vi.fn(() => Promise.resolve(null)),
            transformCallback: vi.fn(() => 11),
        };
        const api = createInvokeApi({ __TAURI_INTERNALS__: internals });
        expect(api).not.toBeNull();
        if (api === null) {
            throw new Error("expected an invoke api");
        }
        await expect(api.listen("console-host-activate", () => undefined)).rejects.toThrow(
            "Tauri webview metadata are not available",
        );
    });

    it("unregisters the callback when event listen is refused", async () => {
        const unregisterCallback = vi.fn();
        const internals = baseInternals({
            invoke: vi.fn(() => Promise.reject(new Error("not allowed"))),
            transformCallback: vi.fn(() => 9),
            unregisterCallback,
        });
        const api = createInvokeApi({ __TAURI_INTERNALS__: internals });
        expect(api).not.toBeNull();
        if (api === null) {
            throw new Error("expected an invoke api");
        }
        await expect(api.listen("console-host-activate", () => undefined)).rejects.toThrow(
            "not allowed",
        );
        expect(unregisterCallback).toHaveBeenCalledWith(9);
    });

    it("requireInvokeApi throws when Tauri internals are absent", () => {
        expect(() => requireInvokeApi({})).toThrow("Tauri internals are not available");
    });
});

describe("windowOrigin", () => {
    it("reads both local origins and look-alike origins verbatim", () => {
        expect(windowOrigin({ location: { origin: "tauri://localhost" } })).toBe(
            "tauri://localhost",
        );
        expect(windowOrigin({ location: { origin: "http://tauri.localhost" } })).toBe(
            "http://tauri.localhost",
        );
        expect(windowOrigin({ location: { origin: "http://tauri.localhost.evil.test" } })).toBe(
            "http://tauri.localhost.evil.test",
        );
    });

    it("returns null when the location origin is absent or not a string", () => {
        expect(windowOrigin({})).toBeNull();
        expect(windowOrigin({ location: {} })).toBeNull();
        expect(windowOrigin({ location: { origin: "" } })).toBeNull();
        expect(windowOrigin({ location: { origin: 42 } })).toBeNull();
    });
});
