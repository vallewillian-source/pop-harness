import { describe, expect, it, vi } from "vitest";
import { CONSOLE_HOST_ACTIVATE_EVENT, createConsoleHostBridge } from "./console-host-bridge.js";
import type { InvokeApi, TauriListenHandler } from "./invoke.js";

type FakeApi = {
    api: InvokeApi;
    calls: Array<[string, Record<string, unknown> | undefined]>;
    listenCalls: string[];
    handlers: TauriListenHandler[];
    unlisten: ReturnType<typeof vi.fn>;
    emit: (payload: unknown) => void;
};

function fakeApi(): FakeApi {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    const listenCalls: string[] = [];
    const handlers: TauriListenHandler[] = [];
    const unlisten = vi.fn(() => undefined);
    const api: InvokeApi = {
        invoke: (cmd, args) => {
            calls.push([cmd, args]);
            return Promise.resolve(true);
        },
        listen: (event, handler) => {
            listenCalls.push(event);
            handlers.push(handler);
            return Promise.resolve(unlisten);
        },
    };
    return {
        api,
        calls,
        listenCalls,
        handlers,
        unlisten,
        emit: (payload) => {
            for (const handler of handlers) {
                handler({ payload });
            }
        },
    };
}

async function flushListen(): Promise<void> {
    await Promise.resolve();
    await Promise.resolve();
}

describe("createConsoleHostBridge", () => {
    it("is frozen and reports version 2", () => {
        const { api } = fakeApi();
        const bridge = createConsoleHostBridge(api);
        expect(bridge.version).toBe(2);
        expect(Object.isFrozen(bridge)).toBe(true);
        expect(() => {
            (bridge as { version: number }).version = 3;
        }).toThrow(TypeError);
    });

    it("maps isSupported, notify, and localSession to console_host commands", async () => {
        const { api, calls } = fakeApi();
        const bridge = createConsoleHostBridge(api);

        await expect(bridge.isSupported()).resolves.toBe(true);
        await expect(
            bridge.notify({ title: "Title", body: "Body", tag: "t1", url: "/inbox", silent: true }),
        ).resolves.toBe(true);
        await expect(bridge.localSession()).resolves.toBe(true);
        await expect(
            bridge.notify({ title: "Title", body: "Body", tag: "t2", url: "/inbox/2" }),
        ).resolves.toBe(true);

        expect(calls).toEqual([
            ["console_host_is_supported", {}],
            [
                "console_host_notify",
                { input: { title: "Title", body: "Body", tag: "t1", url: "/inbox", silent: true } },
            ],
            ["console_host_local_session", {}],
            [
                "console_host_notify",
                { input: { title: "Title", body: "Body", tag: "t2", url: "/inbox/2" } },
            ],
        ]);
    });

    it("delivers string activation paths and paths from object payloads", async () => {
        const fake = fakeApi();
        const bridge = createConsoleHostBridge(fake.api);
        const seen: string[] = [];
        const unsubscribe = bridge.onActivate((path) => {
            seen.push(path);
        });
        expect(typeof unsubscribe).toBe("function");
        expect(fake.listenCalls).toEqual([CONSOLE_HOST_ACTIVATE_EVENT]);
        expect(CONSOLE_HOST_ACTIVATE_EVENT).toBe("console-host-activate");
        await flushListen();

        fake.emit("/inbox/1");
        fake.emit({ path: "/inbox/2" });
        expect(seen).toEqual(["/inbox/1", "/inbox/2"]);
        unsubscribe();
    });

    it("filters non-string activation paths", async () => {
        const fake = fakeApi();
        const bridge = createConsoleHostBridge(fake.api);
        const callback = vi.fn((_path: string) => undefined);
        bridge.onActivate(callback);
        await flushListen();

        fake.emit(42);
        fake.emit(null);
        fake.emit(undefined);
        fake.emit(true);
        fake.emit({ path: 42 });
        fake.emit({ other: "/inbox" });
        fake.emit(["/inbox"]);
        expect(callback).not.toHaveBeenCalled();
    });

    it("unsubscribe removes the listener and stops delivery", async () => {
        const fake = fakeApi();
        const bridge = createConsoleHostBridge(fake.api);
        const callback = vi.fn((_path: string) => undefined);
        const unsubscribe = bridge.onActivate(callback);
        await flushListen();

        fake.emit("/inbox/1");
        expect(callback).toHaveBeenCalledTimes(1);

        unsubscribe();
        expect(fake.unlisten).toHaveBeenCalledTimes(1);
        fake.emit("/inbox/2");
        expect(callback).toHaveBeenCalledTimes(1);

        unsubscribe();
        expect(fake.unlisten).toHaveBeenCalledTimes(1);
    });

    it("unsubscribe before the listener registers still releases it", async () => {
        const fake = fakeApi();
        const bridge = createConsoleHostBridge(fake.api);
        const callback = vi.fn((_path: string) => undefined);
        const unsubscribe = bridge.onActivate(callback);
        unsubscribe();
        await flushListen();
        expect(fake.unlisten).toHaveBeenCalledTimes(1);
        fake.emit("/inbox/1");
        expect(callback).not.toHaveBeenCalled();
    });

    it("rejects a non-function activation callback", () => {
        const { api } = fakeApi();
        const bridge = createConsoleHostBridge(api);
        expect(() =>
            bridge.onActivate("not-a-function" as unknown as (path: string) => void),
        ).toThrow(TypeError);
    });

    it("supports independent subscriptions", async () => {
        const fake = fakeApi();
        const bridge = createConsoleHostBridge(fake.api);
        const first = vi.fn((_path: string) => undefined);
        const second = vi.fn((_path: string) => undefined);
        const offFirst = bridge.onActivate(first);
        bridge.onActivate(second);
        await flushListen();

        fake.emit("/inbox/1");
        expect(first).toHaveBeenCalledTimes(1);
        expect(second).toHaveBeenCalledTimes(1);

        offFirst();
        fake.emit("/inbox/2");
        expect(first).toHaveBeenCalledTimes(1);
        expect(second).toHaveBeenCalledTimes(2);
    });
});
