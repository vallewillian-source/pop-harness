import { describe, expect, it, vi } from "vitest";
import {
    IPC_CHANNELS,
    type LocalServerState,
    type LocalStepOutcome,
    type ProbeResult,
    type ServerState,
} from "../shared/bridge.js";
import {
    isTrustedSenderFrame,
    registerIpcHandlers,
    type IpcHandlerController,
    type IpcInvokeEvent,
    type IpcMainTarget,
} from "./ipc-handlers.js";

const goodFrame = { url: "app://local/connect.html" };
const goodOfflineFrame = { url: "app://local/offline.html" };
const goodSetupFrame = { url: "app://local/setup.html" };
const goodLocalServerFrame = { url: "app://local/local-server.html" };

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

const emptyState: LocalServerState = {
    status: "stopped",
    port: null,
    version: null,
    lastError: null,
    updatedAt: null,
    completedSteps: [],
};

const stepOutcome: LocalStepOutcome = {
    step: "check",
    ok: true,
    skipped: false,
    cancelled: false,
    output: "ok",
    error: null,
    state: emptyState,
};

const validArgs: Record<string, unknown[]> = {
    [IPC_CHANNELS.getServer]: [],
    [IPC_CHANNELS.testServer]: ["127.0.0.1:43123"],
    [IPC_CHANNELS.saveServer]: ["http://127.0.0.1:43123"],
    [IPC_CHANNELS.cancel]: ["back"],
    [IPC_CHANNELS.retry]: [],
    [IPC_CHANNELS.locale]: [],
    [IPC_CHANNELS.localState]: [],
    [IPC_CHANNELS.localCheck]: [],
    [IPC_CHANNELS.localRunStep]: ["check"],
    [IPC_CHANNELS.localCancel]: [],
    [IPC_CHANNELS.localSettingsGet]: [],
    [IPC_CHANNELS.localSettingsSet]: [{ startAtLogin: true }],
    [IPC_CHANNELS.localStart]: [],
    [IPC_CHANNELS.localStop]: [],
    [IPC_CHANNELS.localRestart]: [],
    [IPC_CHANNELS.localRevealToken]: [],
    [IPC_CHANNELS.localOpenFolder]: ["data"],
    [IPC_CHANNELS.choose]: ["local"],
    [IPC_CHANNELS.localTestLlm]: [{ urlBase: "https://llm.example.test/v1", model: "model-a", apiKey: "sk-test" }],
    [IPC_CHANNELS.backToChoice]: [],
};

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
            server: { mode: "prompt", local: true },
        },
        server: "http://127.0.0.1:43123",
        canCancel: true,
        locale: "en-US",
        logoDataUrl: null,
        local: { enabled: true, serverKind: "remote", origin: null },
    };
    const probe: ProbeResult = { ok: true, productName: "POP Harness", loginUrl: "" };
    const controller: IpcHandlerController = {
        getServerState: vi.fn(() => state),
        testServer: vi.fn(async () => probe),
        saveServer: vi.fn(() => ({ ok: true as const, origin: "http://127.0.0.1:43123" })),
        cancel: vi.fn(),
        retry: vi.fn(async () => ({ ok: true as const })),
        localeValue: vi.fn(() => "en-US" as const),
        getLocalState: vi.fn(() => emptyState),
        checkLocal: vi.fn(async () => stepOutcome),
        runLocalStep: vi.fn(async () => stepOutcome),
        cancelLocal: vi.fn(),
        getLocalSettings: vi.fn(() => ({
            startAtLogin: false,
            keepRunning: false,
            setup: {
                organizationName: null,
                departmentName: null,
                defaultLocale: null,
                llmUrlBase: null,
                llmModel: null,
                installModel: true,
                hasLlmKey: false,
            },
        })),
        setLocalSettings: vi.fn(() => ({
            ok: true as const,
            settings: {
                startAtLogin: true,
                keepRunning: false,
                setup: {
                    organizationName: null,
                    departmentName: null,
                    defaultLocale: null,
                    llmUrlBase: null,
                    llmModel: null,
                    installModel: true,
                    hasLlmKey: false,
                },
            },
        })),
        startLocal: vi.fn(async () => emptyState),
        stopLocal: vi.fn(async () => emptyState),
        restartLocal: vi.fn(async () => emptyState),
        revealLocalToken: vi.fn(() => ({ ok: true as const, token: "poph_gt_test" })),
        openLocalFolder: vi.fn(async () => ({ ok: true as const })),
        choose: vi.fn(async () => undefined),
        testLocalLlm: vi.fn(async () => ({ ok: true as const, status: 200, modelCount: 1, ms: 12 })),
        backToChoice: vi.fn(),
    };
    registerIpcHandlers(ipcMain, controller);
    return { handlers, controller, state };
}

function invoke(
    handlers: Map<string, (event: IpcInvokeEvent, ...args: unknown[]) => unknown>,
    channel: string,
    event: IpcInvokeEvent,
    ...args: unknown[]
): unknown {
    const handler = handlers.get(channel);
    if (handler === undefined) {
        throw new Error(`missing handler ${channel}`);
    }
    return handler(event, ...args);
}

describe("isTrustedSenderFrame", () => {
    it.each([
        "app://local/connect.html",
        "app://local/offline.html",
        "app://local/setup.html",
        "app://local/local-server.html",
        "app://local/connect.html?v=1",
        "app://local/offline.html#retry",
    ])("accepts %s", (url) => {
        expect(isTrustedSenderFrame({ url }, "app://local")).toBe(true);
    });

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
                expect(() => invoke(handlers, channel, bad.event, ...validArgs[channel]!)).toThrow(
                    "Untrusted IPC sender",
                );
            });
        }
    }

    it("refuses untrusted senders before revealing a token", () => {
        const { handlers, controller } = setup();
        for (const bad of badEvents) {
            expect(() => invoke(handlers, IPC_CHANNELS.localRevealToken, bad.event)).toThrow(
                "Untrusted IPC sender",
            );
        }
        expect(controller.revealLocalToken).not.toHaveBeenCalled();
    });

    it("accepts every local page for every handler", () => {
        const { handlers } = setup();
        for (const frame of [goodFrame, goodOfflineFrame, goodSetupFrame, goodLocalServerFrame]) {
            for (const channel of channels) {
                expect(() =>
                    invoke(handlers, channel, { senderFrame: frame }, ...validArgs[channel]!),
                ).not.toThrow();
            }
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

    it("forwards the local server lifecycle calls", async () => {
        const { handlers, controller } = setup();
        expect(invoke(handlers, IPC_CHANNELS.localState, { senderFrame: goodSetupFrame })).toEqual(emptyState);
        await expect(invoke(handlers, IPC_CHANNELS.localCheck, { senderFrame: goodSetupFrame })).resolves.toEqual(
            stepOutcome,
        );
        await expect(
            invoke(handlers, IPC_CHANNELS.localRunStep, { senderFrame: goodSetupFrame }, "migrate"),
        ).resolves.toEqual(stepOutcome);
        expect(controller.runLocalStep).toHaveBeenCalledWith("migrate");
        expect(invoke(handlers, IPC_CHANNELS.localCancel, { senderFrame: goodSetupFrame })).toBeUndefined();
        expect(controller.cancelLocal).toHaveBeenCalledTimes(1);
        await expect(invoke(handlers, IPC_CHANNELS.localStart, { senderFrame: goodLocalServerFrame })).resolves.toEqual(
            emptyState,
        );
        await expect(invoke(handlers, IPC_CHANNELS.localStop, { senderFrame: goodLocalServerFrame })).resolves.toEqual(
            emptyState,
        );
        await expect(
            invoke(handlers, IPC_CHANNELS.localRestart, { senderFrame: goodLocalServerFrame }),
        ).resolves.toEqual(emptyState);
        expect(controller.startLocal).toHaveBeenCalledTimes(1);
        expect(controller.stopLocal).toHaveBeenCalledTimes(1);
        expect(controller.restartLocal).toHaveBeenCalledTimes(1);
    });

    it("validates local-run-step against the provisioning steps", () => {
        const { handlers, controller } = setup();
        expect(() => invoke(handlers, IPC_CHANNELS.localRunStep, { senderFrame: goodSetupFrame })).toThrow(
            "Invalid provisioning step",
        );
        expect(() => invoke(handlers, IPC_CHANNELS.localRunStep, { senderFrame: goodSetupFrame }, "bogus")).toThrow(
            "Invalid provisioning step",
        );
        expect(() => invoke(handlers, IPC_CHANNELS.localRunStep, { senderFrame: goodSetupFrame }, 42)).toThrow(
            "Invalid provisioning step",
        );
        expect(() =>
            invoke(handlers, IPC_CHANNELS.localRunStep, { senderFrame: goodSetupFrame }, "check", "extra"),
        ).toThrow("Invalid provisioning step");
        expect(controller.runLocalStep).not.toHaveBeenCalled();
    });

    it("rejects unexpected arguments on parameterless local channels", () => {
        const { handlers, controller } = setup();
        for (const channel of [
            IPC_CHANNELS.localState,
            IPC_CHANNELS.localCheck,
            IPC_CHANNELS.localCancel,
            IPC_CHANNELS.localSettingsGet,
            IPC_CHANNELS.localStart,
            IPC_CHANNELS.localStop,
            IPC_CHANNELS.localRestart,
            IPC_CHANNELS.localRevealToken,
            IPC_CHANNELS.backToChoice,
        ]) {
            expect(() => invoke(handlers, channel, { senderFrame: goodFrame }, "extra")).toThrow(
                "Unexpected IPC arguments",
            );
        }
        expect(controller.checkLocal).not.toHaveBeenCalled();
        expect(controller.revealLocalToken).not.toHaveBeenCalled();
    });

    it("validates local-settings-set shapes strictly", () => {
        const { handlers, controller } = setup();
        for (const bad of [
            undefined,
            null,
            "start",
            [],
            { unknown: true },
            { startAtLogin: "yes" },
            { keepRunning: 1 },
            { setup: null },
            { setup: [] },
            { setup: { unknown: true } },
            { setup: { organizationName: 5 } },
            { setup: { installModel: "yes" } },
            { setup: { llmApiKey: 42 } },
            { setup: { llmUrlBase: "x".repeat(2049) } },
            { setup: { organizationName: "a".repeat(201) } },
            { startAtLogin: true, extra: 1 },
        ]) {
            expect(() => invoke(handlers, IPC_CHANNELS.localSettingsSet, { senderFrame: goodFrame }, bad)).toThrow(
                "Invalid local settings",
            );
        }
        expect(() =>
            invoke(handlers, IPC_CHANNELS.localSettingsSet, { senderFrame: goodFrame }, {}, {}),
        ).toThrow("Invalid local settings");
        expect(controller.setLocalSettings).not.toHaveBeenCalled();
        const update = {
            startAtLogin: true,
            setup: {
                organizationName: "Acme",
                departmentName: null,
                defaultLocale: "en-US",
                llmUrlBase: "https://llm.example/v1",
                llmModel: "model-a",
                installModel: false,
                llmApiKey: "sk-test",
            },
        };
        expect(
            invoke(handlers, IPC_CHANNELS.localSettingsSet, { senderFrame: goodFrame }, update),
        ).toEqual(expect.objectContaining({ ok: true }));
        expect(controller.setLocalSettings).toHaveBeenCalledWith(update);
    });

    it("returns local settings and revealed token only through their channels", async () => {
        const { handlers } = setup();
        const settings = invoke(handlers, IPC_CHANNELS.localSettingsGet, { senderFrame: goodSetupFrame });
        expect(settings).toEqual(
            expect.objectContaining({
                startAtLogin: false,
                keepRunning: false,
            }),
        );
        expect(JSON.stringify(settings)).not.toContain("poph_gt_test");
        expect(invoke(handlers, IPC_CHANNELS.localRevealToken, { senderFrame: goodLocalServerFrame })).toEqual({
            ok: true,
            token: "poph_gt_test",
        });
    });

    it("validates local-open-folder and choose arguments", async () => {
        const { handlers, controller } = setup();
        for (const bad of [undefined, null, "other", "DATA", 1, []]) {
            expect(() => invoke(handlers, IPC_CHANNELS.localOpenFolder, { senderFrame: goodFrame }, bad)).toThrow(
                "Invalid folder kind",
            );
            expect(() => invoke(handlers, IPC_CHANNELS.choose, { senderFrame: goodFrame }, bad)).toThrow(
                "Invalid server choice",
            );
        }
        expect(() =>
            invoke(handlers, IPC_CHANNELS.localOpenFolder, { senderFrame: goodFrame }, "data", "extra"),
        ).toThrow("Invalid folder kind");
        expect(controller.openLocalFolder).not.toHaveBeenCalled();
        await expect(
            invoke(handlers, IPC_CHANNELS.localOpenFolder, { senderFrame: goodLocalServerFrame }, "logs"),
        ).resolves.toEqual({ ok: true });
        expect(controller.openLocalFolder).toHaveBeenCalledWith("logs");
        await expect(
            invoke(handlers, IPC_CHANNELS.choose, { senderFrame: goodSetupFrame }, "remote"),
        ).resolves.toBeUndefined();
        expect(controller.choose).toHaveBeenCalledWith("remote");
        await expect(
            invoke(handlers, IPC_CHANNELS.choose, { senderFrame: goodSetupFrame }, "local"),
        ).resolves.toBeUndefined();
        expect(controller.choose).toHaveBeenCalledWith("local");
    });

    it("localTestLlm validates the payload strictly and forwards the parsed input", async () => {
        const { handlers, controller } = setup();
        for (const bad of [
            undefined,
            null,
            "localhost",
            [],
            {},
            { urlBase: "https://llm.example.test/v1" },
            { urlBase: "", model: "model-a" },
            { urlBase: "   ", model: "model-a" },
            { urlBase: "https://llm.example.test/v1", model: "" },
            { urlBase: "https://llm.example.test/v1", model: "   " },
            { urlBase: "https://llm.example.test/v1", model: "model-a", apiKey: 5 },
            { urlBase: "https://llm.example.test/v1", model: "model-a", unknown: true },
            { urlBase: "x".repeat(2049), model: "model-a" },
            { urlBase: "https://llm.example.test/v1", model: "m".repeat(257) },
            { urlBase: "https://llm.example.test/v1", model: "model-a", apiKey: "k".repeat(8193) },
            { urlBase: "https://llm.example.test/v1\0", model: "model-a" },
        ]) {
            expect(() => invoke(handlers, IPC_CHANNELS.localTestLlm, { senderFrame: goodSetupFrame }, bad)).toThrow(
                "Invalid LLM test input",
            );
        }
        expect(controller.testLocalLlm).not.toHaveBeenCalled();
        await expect(
            invoke(handlers, IPC_CHANNELS.localTestLlm, { senderFrame: goodSetupFrame }, {
                urlBase: "https://llm.example.test/v1",
                model: "model-a",
                apiKey: "sk-secret",
            }),
        ).resolves.toEqual({ ok: true, status: 200, modelCount: 1, ms: 12 });
        expect(controller.testLocalLlm).toHaveBeenCalledWith({
            urlBase: "https://llm.example.test/v1",
            model: "model-a",
            apiKey: "sk-secret",
        });
        await expect(
            invoke(handlers, IPC_CHANNELS.localTestLlm, { senderFrame: goodSetupFrame }, {
                urlBase: "https://llm.example.test/v1",
                model: "model-a",
            }),
        ).resolves.toEqual({ ok: true, status: 200, modelCount: 1, ms: 12 });
        expect(controller.testLocalLlm).toHaveBeenLastCalledWith({
            urlBase: "https://llm.example.test/v1",
            model: "model-a",
        });
    });

    it("backToChoice forwards without arguments", async () => {
        const { handlers, controller } = setup();
        expect(invoke(handlers, IPC_CHANNELS.backToChoice, { senderFrame: goodFrame })).toBeUndefined();
        expect(controller.backToChoice).toHaveBeenCalledTimes(1);
    });
});
