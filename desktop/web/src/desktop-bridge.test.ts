import { describe, expect, it, vi } from "vitest";
import { createDesktopBridge } from "./desktop-bridge.js";
import type { InvokeApi } from "./invoke.js";

const sentinel = { marker: "sentinel" };

function fakeApi() {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    const api: InvokeApi = {
        invoke: (cmd, args) => {
            calls.push([cmd, args]);
            return Promise.resolve(sentinel);
        },
        listen: () => Promise.resolve(() => undefined),
    };
    return { api, calls };
}

describe("createDesktopBridge", () => {
    it("exposes exactly the 20 bridge methods", () => {
        const { api } = fakeApi();
        const bridge = createDesktopBridge(api);
        expect(Object.keys(bridge).sort()).toEqual(
            [
                "backToChoice",
                "cancel",
                "choose",
                "getServer",
                "localCancel",
                "localCheck",
                "localOpenFolder",
                "localRestart",
                "localRevealToken",
                "localRunStep",
                "localSettingsGet",
                "localSettingsSet",
                "localStart",
                "localState",
                "localStop",
                "localTestLlm",
                "locale",
                "retry",
                "saveServer",
                "testServer",
            ].sort(),
        );
        expect(Object.keys(bridge)).toHaveLength(20);
    });

    it("maps every method to its desktop command with the same arguments", async () => {
        const { api, calls } = fakeApi();
        const bridge = createDesktopBridge(api);

        await expect(bridge.getServer()).resolves.toBe(sentinel);
        await expect(bridge.testServer("http://127.0.0.1:7480")).resolves.toBe(sentinel);
        await expect(bridge.saveServer("http://127.0.0.1:7480")).resolves.toBe(sentinel);
        await expect(bridge.cancel()).resolves.toBeUndefined();
        await expect(bridge.cancel("change_server")).resolves.toBeUndefined();
        await expect(bridge.retry()).resolves.toBe(sentinel);
        await expect(bridge.locale()).resolves.toBe(sentinel);
        await expect(bridge.localState()).resolves.toBe(sentinel);
        await expect(bridge.localCheck()).resolves.toBe(sentinel);
        await expect(bridge.localRunStep("config")).resolves.toBe(sentinel);
        await expect(bridge.localCancel()).resolves.toBeUndefined();
        await expect(bridge.localSettingsGet()).resolves.toBe(sentinel);
        await expect(
            bridge.localSettingsSet({ keepRunning: false, setup: { installModel: true } }),
        ).resolves.toBe(sentinel);
        await expect(bridge.localStart()).resolves.toBe(sentinel);
        await expect(bridge.localStop()).resolves.toBe(sentinel);
        await expect(bridge.localRestart()).resolves.toBe(sentinel);
        await expect(bridge.localRevealToken()).resolves.toBe(sentinel);
        await expect(bridge.localOpenFolder("data")).resolves.toBe(sentinel);
        await expect(bridge.choose("local")).resolves.toBeUndefined();
        await expect(
            bridge.localTestLlm({ urlBase: "http://llm.test", model: "m1" }),
        ).resolves.toBe(sentinel);
        await expect(bridge.backToChoice()).resolves.toBeUndefined();

        expect(calls).toEqual([
            ["desktop_get_server", {}],
            ["desktop_test_server", { input: "http://127.0.0.1:7480" }],
            ["desktop_save_server", { origin: "http://127.0.0.1:7480" }],
            ["desktop_cancel", {}],
            ["desktop_cancel", { action: "change_server" }],
            ["desktop_retry", {}],
            ["desktop_locale", {}],
            ["desktop_local_state", {}],
            ["desktop_local_check", {}],
            ["desktop_local_run_step", { step: "config" }],
            ["desktop_local_cancel", {}],
            ["desktop_local_settings_get", {}],
            [
                "desktop_local_settings_set",
                { update: { keepRunning: false, setup: { installModel: true } } },
            ],
            ["desktop_local_start", {}],
            ["desktop_local_stop", {}],
            ["desktop_local_restart", {}],
            ["desktop_local_reveal_token", {}],
            ["desktop_local_open_folder", { kind: "data" }],
            ["desktop_choose", { choice: "local" }],
            ["desktop_local_test_llm", { input: { urlBase: "http://llm.test", model: "m1" } }],
            ["desktop_back_to_choice", {}],
        ]);
    });

    it("propagates invoke failures", async () => {
        const api: InvokeApi = {
            invoke: () => Promise.reject(new Error("command failed")),
            listen: () => Promise.resolve(() => undefined),
        };
        const bridge = createDesktopBridge(api);
        await expect(bridge.getServer()).rejects.toThrow("command failed");
        await expect(bridge.cancel("back")).rejects.toThrow("command failed");
    });

    it("does not call the invoke function itself through a stale reference", () => {
        const { api } = fakeApi();
        const spy = vi.spyOn(api, "invoke");
        const bridge = createDesktopBridge(api);
        void bridge.retry();
        expect(spy).toHaveBeenCalledTimes(1);
    });
});
