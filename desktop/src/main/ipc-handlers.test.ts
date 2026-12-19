import { describe, expect, it, vi } from "vitest";
import { IPC_CHANNELS, type ProbeResult, type ServerState } from "../shared/bridge.js";
import {
    isTrustedSenderFrame,
    registerIpcHandlers,
    type IpcHandlerController,
    type IpcInvokeEvent,
    type IpcMainTarget,
} from "./ipc-handlers.js";

const goodFrame = { url: "app://local/connect.html" };
const goodOfflineFrame = { url: "app://local/offline.html" };

const badEvents: Array<{ name: string; event: IpcInvokeEvent }> = [
    { name: "missing sender frame", event: { senderFrame: null } },
    { name: "undefined sender frame", event: { senderFrame: undefined } },
    { name: "empty url", event: { senderFrame: { url: "" } } },
    { name: "remote https origin", event: { senderFrame: { url: "https://evil.example/connect.html" } } },
    { name: "configured server origin", event: { senderFrame: { url: "http://127.0.0.1:43123/connect.html" } } },
    { name: "foreign app host", event: { senderFrame: { url: "app://other/connect.html" } } },
    { name: "other app page", event: { senderFrame: { url: "app://local/other.html" } } },
    { name: "app origin root", event: { senderFrame: { url: "app://local/" } } },
    { name: "app origin asset", event: { senderFrame: { url: "app://local/assets/app.js" } } },
    { name: "file scheme", event: { senderFrame: { url: "file:///connect.html" } } },
    { name: "malformed url", event: { senderFrame: { url: "not a url" } } },
    { name: "dot segments", event: { senderFrame: { url: "app://local/../connect.html" } } },
    { name: "encoded traversal", event: { senderFrame: { url: "app://local/%2e%2e/connect.html" } } },
    { name: "backslash path", event: { senderFrame: { url: "app://local/..\\connect.html" } } },
];

function setup() {
    const handlers = new Map<string, (event: IpcInvokeEvent, ...args: unknown[]) => unknown>();
    const ipcMain: IpcMainTarget = {
        handle(channel, listener) {
            handlers.set(channel, listener);
        },
    };
    const state: ServerState = {
        profile: {
            schema: 1,
            id: "pop-harness",
            appId: "io.github.vallewillian-source.popharness",
            productName: "POP Harness",
            executableName: "pop-harness",
            description: "POP Harness Console desktop app",
            linuxCategory: "Network",
            server: { mode: "prompt" },
        },
        server: "http://127.0.0.1:43123",
        canCancel: true,
        locale: "en-US",
        logoDataUrl: null,
    };
    const probe: ProbeResult = { ok: true, productName: "POP Harness", loginUrl: "" };
    const controller: IpcHandlerController = {
        getServerState: vi.fn(() => state),
        testServer: vi.fn(async () => probe),
        saveServer: vi.fn(() => ({ ok: true as const, origin: "http://127.0.0.1:43123" })),
        cancel: vi.fn(),
        retry: vi.fn(async () => ({ ok: true as const })),
        localeValue: vi.fn(() => "en-US" as const),
    };
    registerIpcHandlers(ipcMain, controller);
    return { handlers, controller, state };
}

function invoke(handlers: Map<string, (event: IpcInvokeEvent, ...args: unknown[]) => unknown>, channel: string, event: IpcInvokeEvent, ...args: unknown[]): unknown {
    const handler = handlers.get(channel);
    if (handler === undefined) {
        throw new Error(`missing handler ${channel}`);
    }
    return handler(event, ...args);
}

describe("isTrustedSenderFrame", () => {
    it.each(["app://local/connect.html", "app://local/offline.html", "app://local/connect.html?v=1", "app://local/offline.html#retry"])(
        "accepts %s",
        (url) => {
            expect(isTrustedSenderFrame({ url }, "app://local")).toBe(true);
        },
    );

    it.each([
        null,
        undefined,
        {},
        { url: "" },
        { url: "https://127.0.0.1:43123/connect.html" },
        { url: "app://other/connect.html" },
        { url: "app://local/index.html" },
        { url: "app://local/assets/main.js" },
        { url: "app://local/../connect.html" },
        { url: "app://local/connect.html%00" },
        { url: "file:///connect.html" },
        { url: "not a url" },
    ])("refuses %p", (frame) => {
        expect(isTrustedSenderFrame(frame as { url?: string } | null | undefined, "app://local")).toBe(false);
    });

    it("refuses a non-app expected origin", () => {
        expect(isTrustedSenderFrame(goodFrame, "https://example.com")).toBe(false);
    });
});

describe("registerIpcHandlers sender checks", () => {
    const channels = Object.values(IPC_CHANNELS);

    it("registers every bridge channel", () => {
        const { handlers } = setup();
        expect([...handlers.keys()].sort()).toEqual([...channels].sort());
    });

    for (const channel of channels) {
        for (const bad of badEvents) {
            it(`${channel} refuses ${bad.name}`, () => {
                const { handlers } = setup();
                expect(() => invoke(handlers, channel, bad.event, "arg")).toThrow("Untrusted IPC sender");
            });
        }
    }

    it("accepts both local pages for every handler", () => {
        const { handlers } = setup();
        for (const channel of channels) {
            expect(() => invoke(handlers, channel, { senderFrame: goodFrame })).not.toThrow();
            expect(() => invoke(handlers, channel, { senderFrame: goodOfflineFrame })).not.toThrow();
        }
    });
});

describe("registerIpcHandlers behavior", () => {
    it("getServer and locale return controller values", () => {
        const { handlers, controller, state } = setup();
        expect(invoke(handlers, IPC_CHANNELS.getServer, { senderFrame: goodFrame })).toBe(state);
        expect(invoke(handlers, IPC_CHANNELS.locale, { senderFrame: goodFrame })).toBe("en-US");
        expect(controller.getServerState).toHaveBeenCalledTimes(1);
        expect(controller.localeValue).toHaveBeenCalledTimes(1);
    });

    it("testServer validates argument type and forwards strings", async () => {
        const { handlers, controller } = setup();
        expect(invoke(handlers, IPC_CHANNELS.testServer, { senderFrame: goodFrame }, 42)).toEqual({
            ok: false,
            code: "invalid_address",
        });
        expect(invoke(handlers, IPC_CHANNELS.testServer, { senderFrame: goodFrame })).toEqual({
            ok: false,
            code: "invalid_address",
        });
        expect(controller.testServer).not.toHaveBeenCalled();
        await expect(
            invoke(handlers, IPC_CHANNELS.testServer, { senderFrame: goodFrame }, "127.0.0.1:43123"),
        ).resolves.toEqual({ ok: true, productName: "POP Harness", loginUrl: "" });
        expect(controller.testServer).toHaveBeenCalledWith("127.0.0.1:43123");
    });

    it("saveServer validates argument type and forwards strings", () => {
        const { handlers, controller } = setup();
        expect(invoke(handlers, IPC_CHANNELS.saveServer, { senderFrame: goodFrame }, null)).toEqual({
            ok: false,
            code: "invalid_address",
        });
        expect(controller.saveServer).not.toHaveBeenCalled();
        expect(
            invoke(handlers, IPC_CHANNELS.saveServer, { senderFrame: goodFrame }, "http://127.0.0.1:43123"),
        ).toEqual({ ok: true, origin: "http://127.0.0.1:43123" });
        expect(controller.saveServer).toHaveBeenCalledWith("http://127.0.0.1:43123");
    });

    it("cancel accepts undefined, back and change_server and rejects others", () => {
        const { handlers, controller } = setup();
        expect(invoke(handlers, IPC_CHANNELS.cancel, { senderFrame: goodFrame })).toBeUndefined();
        expect(invoke(handlers, IPC_CHANNELS.cancel, { senderFrame: goodFrame }, undefined)).toBeUndefined();
        expect(invoke(handlers, IPC_CHANNELS.cancel, { senderFrame: goodFrame }, "back")).toBeUndefined();
        expect(invoke(handlers, IPC_CHANNELS.cancel, { senderFrame: goodFrame }, "change_server")).toBeUndefined();
        expect(() => invoke(handlers, IPC_CHANNELS.cancel, { senderFrame: goodFrame }, "other")).toThrow(
            "Invalid cancel action",
        );
        expect(controller.cancel).toHaveBeenNthCalledWith(1, undefined);
        expect(controller.cancel).toHaveBeenNthCalledWith(4, "change_server");
    });

    it("retry forwards to the controller", async () => {
        const { handlers, controller } = setup();
        await expect(invoke(handlers, IPC_CHANNELS.retry, { senderFrame: goodFrame })).resolves.toEqual({ ok: true });
        expect(controller.retry).toHaveBeenCalledTimes(1);
    });
});
