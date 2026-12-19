import { describe, expect, it } from "vitest";
import type { ProbeResult, ServerState } from "../shared/bridge.js";
import type { ProductProfile } from "../shared/product.js";
import type { AppPage } from "./constants.js";
import {
    ShellController,
    type SettingsPort,
    type ShellSurface,
    type TimerApi,
} from "./shell-controller.js";
import { emptySettings, type Settings, type WindowState } from "./settings-store.js";

const promptProfile: ProductProfile = {
    schema: 1,
    id: "pop-harness",
    appId: "io.github.vallewillian-source.popharness",
    productName: "POP Harness",
    executableName: "pop-harness",
    description: "POP Harness Console desktop app",
    linuxCategory: "Network",
    server: { mode: "prompt" },
};

const fixedProfile: ProductProfile = {
    ...promptProfile,
    id: "desktop-test",
    appId: "com.example.desktop-test",
    productName: "Desktop Test",
    executableName: "desktop-test",
    server: { mode: "fixed", url: "http://127.0.0.1:43123" },
};

class FakeStore implements SettingsPort {
    settings: Settings;
    failOnLoad = false;
    failOnWrite = false;
    readonly writes: Array<string | null> = [];

    constructor(settings: Settings = emptySettings()) {
        this.settings = settings;
    }

    load(): Settings {
        if (this.failOnLoad) {
            throw new Error("load failed");
        }
        return this.settings;
    }

    get(): Settings {
        return this.settings;
    }

    setServer(server: string | null): Settings {
        if (this.failOnWrite) {
            throw new Error("write failed");
        }
        this.writes.push(server);
        this.settings = { ...this.settings, server };
        return this.settings;
    }

    setWindowState(windowState: WindowState): Settings {
        if (this.failOnWrite) {
            throw new Error("write failed");
        }
        this.settings = { ...this.settings, window: windowState };
        return this.settings;
    }
}

class FakeSurface implements ShellSurface {
    readonly events: string[] = [];
    visible = true;
    minimized = false;
    destroyed = false;

    loadLocal(page: AppPage): void {
        this.events.push(`local:${page}`);
    }

    loadRemote(url: string): void {
        this.events.push(`remote:${url}`);
    }

    isVisible(): boolean {
        return this.visible;
    }

    isMinimized(): boolean {
        return this.minimized;
    }

    isDestroyed(): boolean {
        return this.destroyed;
    }
}

type FakeTimerHandle = {
    callback: () => void;
    ms: number;
    cleared: boolean;
};

class FakeTimer implements TimerApi {
    readonly handles: FakeTimerHandle[] = [];

    setInterval(callback: () => void, ms: number): unknown {
        const handle: FakeTimerHandle = { callback, ms, cleared: false };
        this.handles.push(handle);
        return handle;
    }

    clearInterval(handle: unknown): void {
        (handle as FakeTimerHandle).cleared = true;
    }

    active(): FakeTimerHandle[] {
        return this.handles.filter((handle) => !handle.cleared);
    }

    tick(): void {
        for (const handle of this.active()) {
            handle.callback();
        }
    }
}

const server = "http://127.0.0.1:43123";
const probeOk = (loginUrl = ""): ProbeResult => ({ ok: true, productName: "POP Harness", loginUrl });
const probeFail = (code: "unreachable" | "timeout" | "not_harness" = "unreachable"): ProbeResult => ({ ok: false, code });

async function flush(): Promise<void> {
    await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
}

function setup(options: {
    profile?: ProductProfile;
    savedServer?: string | null;
    probe?: (origin: string) => Promise<ProbeResult>;
}) {
    const store = new FakeStore({ ...emptySettings(), server: options.savedServer ?? null });
    const surface = new FakeSurface();
    const timer = new FakeTimer();
    const probed: string[] = [];
    const probe =
        options.probe ??
        (async (origin: string): Promise<ProbeResult> => {
            probed.push(origin);
            return probeOk();
        });
    const controller = new ShellController({
        profile: options.profile ?? promptProfile,
        logoDataUrl: "data:image/png;base64,AAAA",
        locale: "pt-BR",
        store,
        surface,
        probe: (origin) => {
            if (options.probe === undefined) {
                return probe(origin);
            }
            probed.push(origin);
            return probe(origin);
        },
        timer,
    });
    return { controller, store, surface, timer, probed };
}

describe("ShellController prompt mode", () => {
    it("shows the connect page on first run with no saved server", async () => {
        const { controller, surface, probed, store } = setup({ savedServer: null });
        await controller.start();
        expect(probed).toEqual([]);
        expect(surface.events).toEqual(["local:connect"]);
        expect(controller.getMode()).toBe("connect");
        const state: ServerState = controller.getServerState();
        expect(state).toEqual({
            profile: promptProfile,
            server: null,
            canCancel: false,
            locale: "pt-BR",
            logoDataUrl: "data:image/png;base64,AAAA",
        });
        expect(controller.localeValue()).toBe("pt-BR");
        expect(controller.guardContext()).toEqual({
            serverOrigin: null,
            loginOrigin: null,
            appOrigin: "app://local",
        });
        expect(store.settings.server).toBeNull();
    });

    it("probes a saved server and opens the Console on success", async () => {
        const { controller, surface, probed, store } = setup({
            savedServer: server,
            probe: async () => probeOk("https://auth.example.com/login?return=x"),
        });
        await controller.start();
        expect(probed).toEqual([server]);
        expect(surface.events).toEqual([`remote:${server}`]);
        expect(controller.getMode()).toBe("remote");
        expect(controller.getServerState()).toMatchObject({ server, canCancel: false });
        expect(controller.guardContext()).toEqual({
            serverOrigin: server,
            loginOrigin: "https://auth.example.com",
            appOrigin: "app://local",
        });
        expect(store.writes).toEqual([]);
    });

    it("opens the offline page and retries every 10 seconds while visible", async () => {
        let result: ProbeResult = probeFail("timeout");
        const { controller, surface, timer, probed } = setup({
            savedServer: server,
            probe: async () => result,
        });
        await controller.start();
        expect(surface.events).toEqual(["local:offline"]);
        expect(controller.getMode()).toBe("offline");
        expect(timer.active()).toHaveLength(1);
        expect(timer.active()[0]!.ms).toBe(10_000);

        timer.tick();
        await flush();
        expect(probed).toHaveLength(2);
        expect(surface.events).toEqual(["local:offline"]);
        expect(controller.getMode()).toBe("offline");
        expect(timer.active()).toHaveLength(1);

        surface.visible = false;
        timer.tick();
        await flush();
        expect(probed).toHaveLength(2);
        surface.visible = true;
        surface.minimized = true;
        timer.tick();
        await flush();
        expect(probed).toHaveLength(2);
        surface.minimized = false;
        surface.destroyed = true;
        timer.tick();
        await flush();
        expect(probed).toHaveLength(2);
        surface.destroyed = false;

        result = probeOk();
        timer.tick();
        await flush();
        expect(probed).toHaveLength(3);
        expect(surface.events).toEqual(["local:offline", `remote:${server}`]);
        expect(controller.getMode()).toBe("remote");
        expect(timer.active()).toHaveLength(0);
    });

    it("handles manual retry from the offline page", async () => {
        let result: ProbeResult = probeFail("unreachable");
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: async () => result,
        });
        await controller.start();
        expect(await controller.retry()).toEqual({ ok: false, code: "unreachable" });
        expect(controller.getMode()).toBe("offline");
        result = probeOk();
        expect(await controller.retry()).toEqual({ ok: true });
        expect(controller.getMode()).toBe("remote");
        expect(surface.events.at(-1)).toBe(`remote:${server}`);
        expect(timer.active()).toHaveLength(0);
        expect(await controller.retry()).toEqual({ ok: false, code: "invalid_address" });
    });

    it("returns to offline on did-fail-load of the main frame except when aborted", async () => {
        const { controller, surface, timer } = setup({ savedServer: server });
        await controller.start();
        controller.handleRemoteFailLoad(-105, false);
        expect(controller.getMode()).toBe("remote");
        controller.handleRemoteFailLoad(-3, true);
        expect(controller.getMode()).toBe("remote");
        controller.handleRemoteFailLoad(-105, true);
        expect(controller.getMode()).toBe("offline");
        expect(surface.events).toEqual([`remote:${server}`, "local:offline"]);
        expect(timer.active()).toHaveLength(1);
    });

    it("normalizes and probes input in testServer and rejects invalid input", async () => {
        const { controller, probed } = setup({
            savedServer: null,
            probe: async () => probeOk("https://auth.example.com/login"),
        });
        expect(await controller.testServer("ftp://example.com")).toEqual({ ok: false, code: "invalid_address" });
        expect(probed).toEqual([]);
        expect(await controller.testServer("127.0.0.1:43123/")).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "https://auth.example.com/login",
        });
        expect(probed).toEqual(["http://127.0.0.1:43123"]);
    });

    it("saves the server atomically before loading the Console", async () => {
        const order: string[] = [];
        const { controller, surface, store } = setup({ savedServer: null });
        const originalSetServer = store.setServer.bind(store);
        store.setServer = (origin: string | null) => {
            order.push(`store:${origin}`);
            return originalSetServer(origin);
        };
        const originalLoadRemote = surface.loadRemote.bind(surface);
        surface.loadRemote = (url: string) => {
            order.push(`remote:${url}`);
            originalLoadRemote(url);
        };
        surface.loadLocal = (page: AppPage) => {
            order.push(`local:${page}`);
            surface.events.push(`local:${page}`);
        };
        await controller.start();
        expect(await controller.testServer(server)).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "",
        });
        expect(controller.saveServer("http://127.0.0.1:43123/path")).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer("ftp://127.0.0.1")).toEqual({ ok: false, code: "invalid_address" });
        expect(store.writes).toEqual([]);
        expect(controller.saveServer(server)).toEqual({ ok: true, origin: server });
        expect(order).toEqual(["local:connect", `store:${server}`, `remote:${server}`]);
        expect(controller.getMode()).toBe("remote");
        expect(controller.getServerState()).toMatchObject({ server, canCancel: false });
        expect(store.settings.server).toBe(server);
        expect(controller.guardContext().serverOrigin).toBe(server);
    });

    it("returns write_failed without loading the Console when settings cannot be written", async () => {
        const { controller, surface, store } = setup({ savedServer: null });
        await controller.start();
        await controller.testServer(server);
        store.failOnWrite = true;
        surface.events.length = 0;
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "write_failed" });
        expect(surface.events).toEqual([]);
        expect(controller.getMode()).toBe("connect");
        store.failOnWrite = false;
        expect(controller.saveServer(server)).toEqual({ ok: true, origin: server });
    });

    it("keeps the login_url origin scoped to the server it came from", async () => {
        const other = "https://other.example.com";
        const seen: string[] = [];
        const { controller, surface } = setup({
            savedServer: null,
            probe: async (origin) => {
                seen.push(origin);
                return origin === server ? probeOk("https://auth.example.com/login") : probeOk();
            },
        });
        await controller.start();
        await controller.testServer(server);
        expect(controller.saveServer(server)).toEqual({ ok: true, origin: server });
        expect(seen).toEqual([server]);
        expect(controller.guardContext()).toEqual({
            serverOrigin: server,
            loginOrigin: "https://auth.example.com",
            appOrigin: "app://local",
        });
        controller.cancel("change_server");
        expect(await controller.testServer(other)).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "",
        });
        expect(controller.saveServer(other)).toEqual({ ok: true, origin: other });
        expect(surface.events.at(-1)).toBe(`remote:${other}`);
        expect(controller.guardContext()).toEqual({
            serverOrigin: other,
            loginOrigin: null,
            appOrigin: "app://local",
        });
    });

    it("opens the connect page from the menu, prefills state and returns on cancel", async () => {
        const { controller, surface } = setup({ savedServer: server });
        await controller.start();
        controller.openConnectFromMenu();
        expect(surface.events.at(-1)).toBe("local:connect");
        expect(controller.getMode()).toBe("connect");
        expect(controller.getServerState()).toMatchObject({ server, canCancel: true });
        controller.openConnectFromMenu();
        expect(surface.events.filter((event) => event === "local:connect")).toHaveLength(1);
        controller.cancel("back");
        expect(controller.getMode()).toBe("remote");
        expect(surface.events.at(-1)).toBe(`remote:${server}`);
        expect(controller.getServerState().canCancel).toBe(false);
    });

    it("handles cancel(change_server) from the Console and from offline", async () => {
        let result: ProbeResult = probeOk();
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: async () => result,
        });
        await controller.start();
        controller.cancel("change_server");
        expect(controller.getMode()).toBe("connect");
        expect(controller.getServerState().canCancel).toBe(true);
        controller.cancel();
        expect(controller.getMode()).toBe("remote");
        expect(controller.getServerState().canCancel).toBe(false);

        result = probeFail("unreachable");
        controller.handleRemoteFailLoad(-105, true);
        expect(controller.getMode()).toBe("offline");
        expect(timer.active()).toHaveLength(1);
        controller.cancel("change_server");
        expect(controller.getMode()).toBe("connect");
        expect(controller.getServerState().canCancel).toBe(true);
        expect(timer.active()).toHaveLength(0);
        controller.cancel("back");
        expect(controller.getMode()).toBe("offline");
        expect(surface.events.at(-1)).toBe("local:offline");
        expect(timer.active()).toHaveLength(1);
    });

    it("ignores cancel on a first-run connect page and change_server without a saved server", async () => {
        const { controller, surface } = setup({ savedServer: null });
        await controller.start();
        controller.cancel("back");
        controller.cancel("change_server");
        controller.cancel();
        expect(controller.getMode()).toBe("connect");
        expect(surface.events).toEqual(["local:connect"]);
        expect(controller.getServerState().canCancel).toBe(false);
    });

    it("keeps the offline screen while the window is recreated and resumes", async () => {
        let result: ProbeResult = probeFail("unreachable");
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: async () => result,
        });
        await controller.start();
        expect(controller.getMode()).toBe("offline");
        controller.resume();
        expect(surface.events.at(-1)).toBe("local:offline");
        expect(timer.active()).toHaveLength(1);
        result = probeOk();
        await controller.retry();
        controller.resume();
        expect(controller.getMode()).toBe("remote");
        expect(surface.events.at(-1)).toBe(`remote:${server}`);
    });

    it("treats an unreadable settings load as empty", async () => {
        const { controller, store } = setup({ savedServer: server });
        store.failOnLoad = true;
        await controller.start();
        expect(controller.getMode()).toBe("connect");
        expect(controller.getServerState().server).toBeNull();
    });

    it("rejects saveServer outside connect mode while the startup probe is pending", async () => {
        let resolveStart: (result: ProbeResult) => void = () => undefined;
        const { controller, surface, store } = setup({
            savedServer: server,
            probe: () =>
                new Promise<ProbeResult>((resolve) => {
                    resolveStart = resolve;
                }),
        });
        const starting = controller.start();
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
        expect(store.writes).toEqual([]);
        resolveStart(probeOk());
        await starting;
        expect(controller.getMode()).toBe("remote");
        expect(surface.events).toEqual([`remote:${server}`]);
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
    });

    it("rejects saveServer without a fresh successful probe in connect mode", async () => {
        let result: ProbeResult = probeFail("unreachable");
        const { controller, store, surface } = setup({
            savedServer: null,
            probe: async () => result,
        });
        await controller.start();
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
        expect(await controller.testServer(server)).toEqual({ ok: false, code: "unreachable" });
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
        result = probeOk();
        expect(await controller.testServer(server)).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "",
        });
        result = probeFail("timeout");
        expect(await controller.testServer(server)).toEqual({ ok: false, code: "timeout" });
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
        expect(store.writes).toEqual([]);
        expect(surface.events).toEqual(["local:connect"]);
    });

    it("rejects saveServer for a different origin or an origin shared/url.ts refuses", async () => {
        const { controller, store } = setup({
            savedServer: null,
            probe: async () => probeOk(),
        });
        await controller.start();
        expect(await controller.testServer(server)).toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "",
        });
        expect(controller.saveServer("https://other.example")).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer(`${server}/`)).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer("https://example.org:0")).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer("http://example.org:99999")).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer("https://user:pass@example.org")).toEqual({ ok: false, code: "invalid_address" });
        expect(store.writes).toEqual([]);
        expect(controller.saveServer(server)).toEqual({ ok: true, origin: server });
        expect(store.writes).toEqual([server]);
    });

    it("ignores a stale testServer success after a newer probe starts", async () => {
        let resolveFirst: (result: ProbeResult) => void = () => undefined;
        let calls = 0;
        const other = "https://other.example";
        const { controller, store } = setup({
            savedServer: null,
            probe: (origin) => {
                calls += 1;
                if (calls === 1 && origin === server) {
                    return new Promise<ProbeResult>((resolve) => {
                        resolveFirst = resolve;
                    });
                }
                return Promise.resolve(probeOk());
            },
        });
        await controller.start();
        const first = controller.testServer(server);
        const second = controller.testServer(other);
        await expect(second).resolves.toEqual({
            ok: true,
            productName: "POP Harness",
            loginUrl: "",
        });
        resolveFirst(probeOk());
        await first;
        expect(controller.saveServer(server)).toEqual({ ok: false, code: "invalid_address" });
        expect(controller.saveServer(other)).toEqual({ ok: true, origin: other });
        expect(store.writes).toEqual([other]);
    });

    it("ignores stale testServer results after leaving connect mode", async () => {
        let resolveProbe: (result: ProbeResult) => void = () => undefined;
        const other = "https://other.example";
        const { controller, surface } = setup({
            savedServer: server,
            probe: (origin) => {
                if (origin === other) {
                    return new Promise<ProbeResult>((resolve) => {
                        resolveProbe = resolve;
                    });
                }
                return Promise.resolve(probeOk());
            },
        });
        await controller.start();
        controller.openConnectFromMenu();
        const pending = controller.testServer(other);
        controller.cancel("back");
        expect(controller.getMode()).toBe("remote");
        resolveProbe(probeOk());
        await pending;
        controller.openConnectFromMenu();
        expect(controller.saveServer(other)).toEqual({ ok: false, code: "invalid_address" });
        expect(surface.events.at(-1)).toBe("local:connect");
    });

    it("ignores a stale deferred offline retry that succeeds after opening connect", async () => {
        let resolveRetry: (result: ProbeResult) => void = () => undefined;
        let calls = 0;
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: () => {
                calls += 1;
                if (calls === 1) {
                    return Promise.resolve(probeFail("unreachable"));
                }
                return new Promise<ProbeResult>((resolve) => {
                    resolveRetry = resolve;
                });
            },
        });
        await controller.start();
        expect(controller.getMode()).toBe("offline");
        const retrying = controller.retry();
        controller.cancel("change_server");
        expect(controller.getMode()).toBe("connect");
        expect(timer.active()).toHaveLength(0);
        surface.events.length = 0;
        resolveRetry(probeOk());
        await retrying;
        await flush();
        expect(controller.getMode()).toBe("connect");
        expect(surface.events).toEqual([]);
        expect(timer.active()).toHaveLength(0);
    });

    it("ignores a stale deferred offline retry that fails after opening connect", async () => {
        let resolveRetry: (result: ProbeResult) => void = () => undefined;
        let calls = 0;
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: () => {
                calls += 1;
                if (calls === 1) {
                    return Promise.resolve(probeFail("unreachable"));
                }
                return new Promise<ProbeResult>((resolve) => {
                    resolveRetry = resolve;
                });
            },
        });
        await controller.start();
        const retrying = controller.retry();
        controller.cancel("change_server");
        surface.events.length = 0;
        resolveRetry(probeFail("timeout"));
        await retrying;
        await flush();
        expect(controller.getMode()).toBe("connect");
        expect(surface.events).toEqual([]);
        expect(timer.active()).toHaveLength(0);
    });

    it("stops timers and ignores old probe results when the window closes", async () => {
        let resolveRetry: (result: ProbeResult) => void = () => undefined;
        let calls = 0;
        const { controller, surface, timer } = setup({
            savedServer: server,
            probe: () => {
                calls += 1;
                if (calls === 1) {
                    return Promise.resolve(probeFail("unreachable"));
                }
                return new Promise<ProbeResult>((resolve) => {
                    resolveRetry = resolve;
                });
            },
        });
        await controller.start();
        const retrying = controller.retry();
        controller.handleWindowClosed();
        expect(timer.active()).toHaveLength(0);
        resolveRetry(probeOk());
        await retrying;
        await flush();
        expect(controller.getMode()).toBe("offline");
        expect(surface.events).toEqual(["local:offline"]);
        controller.resume();
        expect(surface.events).toEqual(["local:offline", "local:offline"]);
        expect(timer.active()).toHaveLength(1);
        controller.dispose();
        expect(timer.active()).toHaveLength(0);
    });
});

describe("ShellController fixed mode", () => {
    it("uses only the profile origin and never offers change server", async () => {
        const { controller, surface, probed, store } = setup({
            profile: fixedProfile,
            savedServer: "https://evil.example",
        });
        await controller.start();
        expect(probed).toEqual(["http://127.0.0.1:43123"]);
        expect(surface.events).toEqual(["remote:http://127.0.0.1:43123"]);
        expect(controller.getServerState()).toMatchObject({
            server: "http://127.0.0.1:43123",
            canCancel: false,
        });
        expect(store.settings.server).toBe("https://evil.example");
        expect(store.writes).toEqual([]);
        controller.openConnectFromMenu();
        controller.cancel("change_server");
        expect(surface.events).toEqual(["remote:http://127.0.0.1:43123"]);
        expect(controller.saveServer("http://127.0.0.1:43123")).toEqual({ ok: false, code: "not_prompt_mode" });
        expect(store.writes).toEqual([]);
    });

    it("opens the offline page on failure and retries the fixed origin", async () => {
        let result: ProbeResult = probeFail("unreachable");
        const { controller, surface, probed, timer } = setup({
            profile: fixedProfile,
            savedServer: "https://evil.example",
            probe: async () => result,
        });
        await controller.start();
        expect(surface.events).toEqual(["local:offline"]);
        expect(controller.getServerState()).toMatchObject({
            server: "http://127.0.0.1:43123",
            canCancel: false,
        });
        expect(controller.guardContext().serverOrigin).toBe("http://127.0.0.1:43123");
        controller.cancel("change_server");
        expect(controller.getMode()).toBe("offline");
        expect(surface.events).toEqual(["local:offline"]);
        result = probeOk();
        expect(await controller.retry()).toEqual({ ok: true });
        expect(probed).toEqual(["http://127.0.0.1:43123", "http://127.0.0.1:43123"]);
        expect(surface.events.at(-1)).toBe("remote:http://127.0.0.1:43123");
        expect(timer.active()).toHaveLength(0);
    });
});
