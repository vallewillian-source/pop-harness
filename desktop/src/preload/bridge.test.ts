import { describe, expect, it } from "vitest";
import { IPC_CHANNELS } from "../shared/bridge.js";
import { createDesktopBridge, type InvokeFn } from "./bridge.js";

function setup(response: unknown = { ok: true }) {
    const calls: Array<{ channel: string; args: unknown[] }> = [];
    const invoke: InvokeFn = async (channel, ...args) => {
        calls.push({ channel, args });
        return response;
    };
    return { bridge: createDesktopBridge(invoke), calls };
}

describe("preload desktop bridge", () => {
    it("exposes exactly the six bridge operations", () => {
        const { bridge } = setup();
        expect(Object.keys(bridge).sort()).toEqual([
            "cancel",
            "getServer",
            "locale",
            "retry",
            "saveServer",
            "testServer",
        ]);
    });

    it("forwards each method to its IPC channel", async () => {
        const { bridge, calls } = setup({ ok: true });
        await expect(bridge.getServer()).resolves.toEqual({ ok: true });
        await expect(bridge.testServer("127.0.0.1:18491")).resolves.toEqual({ ok: true });
        await expect(bridge.saveServer("http://127.0.0.1:18491")).resolves.toEqual({ ok: true });
        await expect(bridge.cancel()).resolves.toBeUndefined();
        await expect(bridge.cancel("change_server")).resolves.toBeUndefined();
        await expect(bridge.cancel("back")).resolves.toBeUndefined();
        await expect(bridge.retry()).resolves.toEqual({ ok: true });
        await expect(bridge.locale()).resolves.toEqual({ ok: true });
        expect(calls).toEqual([
            { channel: IPC_CHANNELS.getServer, args: [] },
            { channel: IPC_CHANNELS.testServer, args: ["127.0.0.1:18491"] },
            { channel: IPC_CHANNELS.saveServer, args: ["http://127.0.0.1:18491"] },
            { channel: IPC_CHANNELS.cancel, args: [undefined] },
            { channel: IPC_CHANNELS.cancel, args: ["change_server"] },
            { channel: IPC_CHANNELS.cancel, args: ["back"] },
            { channel: IPC_CHANNELS.retry, args: [] },
            { channel: IPC_CHANNELS.locale, args: [] },
        ]);
    });

    it("propagates IPC rejections", async () => {
        const bridge = createDesktopBridge(async () => {
            throw new Error("Untrusted IPC sender");
        });
        await expect(bridge.getServer()).rejects.toThrow("Untrusted IPC sender");
        await expect(bridge.testServer("x")).rejects.toThrow("Untrusted IPC sender");
        await expect(bridge.saveServer("x")).rejects.toThrow("Untrusted IPC sender");
        await expect(bridge.cancel("back")).rejects.toThrow("Untrusted IPC sender");
        await expect(bridge.retry()).rejects.toThrow("Untrusted IPC sender");
        await expect(bridge.locale()).rejects.toThrow("Untrusted IPC sender");
    });
});
