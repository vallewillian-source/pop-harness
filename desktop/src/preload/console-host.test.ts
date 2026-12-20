import { readFileSync } from "node:fs";
import * as ts from "typescript";
import { describe, expect, it } from "vitest";
import * as vm from "node:vm";

const source = readFileSync(new URL("./console-host.ts", import.meta.url), "utf8");

type Invocation = { channel: string; args: unknown[] };

function loadPreload() {
    const exposed = new Map<string, Record<string, unknown>>();
    const invocations: Invocation[] = [];
    const listeners = new Map<string, Array<(...args: unknown[]) => void>>();
    const fakeElectron = {
        contextBridge: {
            exposeInMainWorld(key: string, api: Record<string, unknown>) {
                exposed.set(key, api);
            },
        },
        ipcRenderer: {
            invoke(channel: string, ...args: unknown[]): Promise<unknown> {
                invocations.push({ channel, args });
                if (channel === "console-host:is-supported") {
                    return Promise.resolve(true);
                }
                if (channel === "console-host:notify") {
                    return Promise.resolve(true);
                }
                if (channel === "console-host:local-session") {
                    return Promise.resolve({ token: "poph_local_test" });
                }
                return Promise.resolve(false);
            },
            on(channel: string, listener: (...args: unknown[]) => void) {
                const current = listeners.get(channel) ?? [];
                current.push(listener);
                listeners.set(channel, current);
            },
            removeListener(channel: string, listener: (...args: unknown[]) => void) {
                const current = listeners.get(channel) ?? [];
                const index = current.indexOf(listener);
                if (index !== -1) {
                    current.splice(index, 1);
                }
                listeners.set(channel, current);
            },
        },
    };
    const compiled = ts.transpileModule(source, {
        compilerOptions: {
            module: ts.ModuleKind.CommonJS,
            target: ts.ScriptTarget.ES2022,
        },
    }).outputText;
    const context = vm.createContext({
        require: (name: string) => {
            if (name !== "electron") {
                throw new Error(`unexpected module: ${name}`);
            }
            return fakeElectron;
        },
        exports: {},
        module: { exports: {} },
    });
    vm.runInContext(compiled, context);
    return { exposed, invocations, listeners };
}

describe("console-host preload", () => {
    it("is a self-contained CommonJS script with no imports or exports", () => {
        expect(source).not.toMatch(/^\s*import\s/m);
        expect(source).not.toMatch(/^\s*export\s/m);
        expect(source).toContain('require("electron")');
        expect(source).not.toContain("../shared/");
        expect(source).not.toContain("./bridge");
        expect(source).not.toMatch(/ipcRenderer\.send\b/);
    });

    it("exposes only window.consoleHost with the five version 2 members", () => {
        const { exposed } = loadPreload();
        expect([...exposed.keys()]).toEqual(["consoleHost"]);
        const api = exposed.get("consoleHost")!;
        expect(Object.keys(api).sort()).toEqual([
            "isSupported",
            "localSession",
            "notify",
            "onActivate",
            "version",
        ]);
        expect(api["version"]).toBe(2);
        expect(typeof api["isSupported"]).toBe("function");
        expect(typeof api["notify"]).toBe("function");
        expect(typeof api["localSession"]).toBe("function");
        expect(typeof api["onActivate"]).toBe("function");
        expect(Object.isFrozen(api)).toBe(true);
    });

    it("isSupported invokes the is-supported channel", async () => {
        const { exposed, invocations } = loadPreload();
        const api = exposed.get("consoleHost")!;
        await expect((api["isSupported"] as () => Promise<boolean>)()).resolves.toBe(true);
        expect(invocations).toEqual([{ channel: "console-host:is-supported", args: [] }]);
    });

    it("notify forwards the payload over the notify channel", async () => {
        const { exposed, invocations } = loadPreload();
        const api = exposed.get("consoleHost")!;
        const payload = { title: "Hello", body: "World", tag: "conversation:1", url: "/inbox/1", silent: false };
        await expect((api["notify"] as (input: unknown) => Promise<boolean>)(payload)).resolves.toBe(true);
        expect(invocations).toEqual([{ channel: "console-host:notify", args: [payload] }]);
    });

    it("localSession invokes the local-session channel without arguments", async () => {
        const { exposed, invocations } = loadPreload();
        const api = exposed.get("consoleHost")!;
        await expect((api["localSession"] as () => Promise<unknown>)()).resolves.toEqual({
            token: "poph_local_test",
        });
        expect(invocations).toEqual([{ channel: "console-host:local-session", args: [] }]);
    });

    it("onActivate subscribes, filters paths and unsubscribes", () => {
        const { exposed, listeners } = loadPreload();
        const api = exposed.get("consoleHost")!;
        const received: string[] = [];
        const unsubscribe = (api["onActivate"] as (callback: (path: string) => void) => () => void)((path) => {
            received.push(path);
        });
        expect(listeners.get("console-host:activate")).toHaveLength(1);
        const listener = listeners.get("console-host:activate")![0]!;
        listener({}, "/inbox/1");
        listener({}, 42);
        expect(received).toEqual(["/inbox/1"]);
        unsubscribe();
        expect(listeners.get("console-host:activate")).toHaveLength(0);
    });

    it("onActivate refuses a non-function callback", () => {
        const { exposed } = loadPreload();
        const api = exposed.get("consoleHost")!;
        expect(() => (api["onActivate"] as (callback: unknown) => unknown)(null)).toThrow(
            "onActivate requires a function",
        );
    });
});
