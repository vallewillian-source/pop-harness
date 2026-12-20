import { describe, expect, it, vi } from "vitest";
import { CONSOLE_HOST_CHANNELS } from "../shared/bridge.js";
import {
    LOCAL_SESSION_RATE_WINDOW_MS,
    register,
    type LocalSessionIpcEvent,
    type LocalSessionIpcTarget,
    type LocalSessionOptions,
    type LocalSessionProvider,
    type LocalSessionSenderFrame,
} from "./console-host-session.js";

const MANAGED_ORIGIN = "http://127.0.0.1:7480";
const FIXED_ORIGIN = "http://127.0.0.1:18491";
const TEST_TOKEN = "pophg_local_session_test";

type FakeFrame = LocalSessionSenderFrame & {
    parent: unknown;
    top: unknown;
};

function makeFrame(url: string = `${MANAGED_ORIGIN}/login`): FakeFrame {
    const frame: FakeFrame = {
        url,
        origin: new URL(url).origin,
        parent: null,
        top: null,
    };
    frame.top = frame;
    return frame;
}

function makeEvent(frame: LocalSessionSenderFrame = makeFrame()): LocalSessionIpcEvent {
    return {
        senderFrame: frame,
        sender: { mainFrame: frame },
    };
}

function install(provider: LocalSessionProvider, options: LocalSessionOptions = {}) {
    const handlers = new Map<string, (event: LocalSessionIpcEvent, ...args: unknown[]) => unknown>();
    const ipcMain: LocalSessionIpcTarget = {
        handle(channel, listener) {
            handlers.set(channel, listener);
        },
    };
    register(ipcMain, provider, options);
    return {
        handlers,
        invoke(event: LocalSessionIpcEvent, ...args: unknown[]): unknown {
            const handler = handlers.get(CONSOLE_HOST_CHANNELS.localSession);
            if (handler === undefined) {
                throw new Error("local-session handler not registered");
            }
            return handler(event, ...args);
        },
    };
}

describe("console-host local session IPC", () => {
    it("registers only the local-session channel and returns the managed token to the top frame", () => {
        const provider = vi.fn<LocalSessionProvider>(() => ({
            origin: MANAGED_ORIGIN,
            token: TEST_TOKEN,
        }));
        const { handlers, invoke } = install(provider);

        expect([...handlers.keys()]).toEqual([CONSOLE_HOST_CHANNELS.localSession]);
        expect(invoke(makeEvent())).toEqual({ token: TEST_TOKEN });
        expect(provider).toHaveBeenCalledTimes(1);
    });

    it("returns null for a sender from a different origin", () => {
        const provider: LocalSessionProvider = () => ({ origin: MANAGED_ORIGIN, token: TEST_TOKEN });
        const { invoke } = install(provider);

        expect(invoke(makeEvent(makeFrame("https://evil.example/login")))).toBeNull();
        expect(invoke(makeEvent(makeFrame("http://127.0.0.1:7481/login")))).toBeNull();
        expect(invoke(makeEvent(makeFrame("file:///tmp/login.html")))).toBeNull();
        const contradictory = makeFrame(`${MANAGED_ORIGIN}/login`);
        contradictory.origin = "https://evil.example";
        expect(invoke(makeEvent(contradictory))).toBeNull();
    });

    it("returns null for a fixed non-managed origin", () => {
        const provider: LocalSessionProvider = () => ({ origin: MANAGED_ORIGIN, token: TEST_TOKEN });
        const { invoke } = install(provider);

        expect(invoke(makeEvent(makeFrame(`${FIXED_ORIGIN}/orgs/org_1/inicio`)))).toBeNull();
        const unmanaged = install(() => null);
        expect(unmanaged.invoke(makeEvent(makeFrame(`${FIXED_ORIGIN}/orgs/org_1/inicio`)))).toBeNull();
    });

    it("refuses a frame that is not the top frame of the view", () => {
        const provider: LocalSessionProvider = () => ({ origin: MANAGED_ORIGIN, token: TEST_TOKEN });
        const { invoke } = install(provider);
        const iframe: FakeFrame = {
            url: `${MANAGED_ORIGIN}/login`,
            origin: MANAGED_ORIGIN,
            parent: makeFrame(),
            top: makeFrame(),
        };
        const topMismatch = makeFrame();
        topMismatch.top = makeFrame();
        const mainFrameMismatch: LocalSessionIpcEvent = {
            senderFrame: makeFrame(),
            sender: { mainFrame: makeFrame() },
        };

        expect(() => invoke(makeEvent(iframe))).toThrow("Untrusted IPC sender");
        expect(() => invoke(makeEvent(topMismatch))).toThrow("Untrusted IPC sender");
        expect(() => invoke(mainFrameMismatch)).toThrow("Untrusted IPC sender");
        expect(() => invoke({ senderFrame: null, sender: { mainFrame: makeFrame() } })).toThrow(
            "Untrusted IPC sender",
        );
        expect(() => invoke({ senderFrame: makeFrame(), sender: null })).toThrow(
            "Untrusted IPC sender",
        );
    });

    it("returns null when the managed origin or token is missing or invalid", () => {
        const { invoke } = install(() => ({ origin: "", token: TEST_TOKEN }));
        expect(invoke(makeEvent())).toBeNull();
        const pathOrigin = install(() => ({ origin: `${MANAGED_ORIGIN}/login`, token: TEST_TOKEN }));
        expect(pathOrigin.invoke(makeEvent())).toBeNull();
        const credentials = install(() => ({
            origin: "http://user:pass@127.0.0.1:7480",
            token: TEST_TOKEN,
        }));
        expect(credentials.invoke(makeEvent())).toBeNull();
        const emptyToken = install(() => ({ origin: MANAGED_ORIGIN, token: "   " }));
        expect(emptyToken.invoke(makeEvent())).toBeNull();
        const throwing = install(() => {
            throw new Error("controller not ready");
        });
        expect(throwing.invoke(makeEvent())).toBeNull();
    });

    it("rate limits grants to one per second", () => {
        let clock = 1000;
        const provider: LocalSessionProvider = () => ({ origin: MANAGED_ORIGIN, token: TEST_TOKEN });
        const { invoke } = install(provider, { now: () => clock });

        expect(invoke(makeEvent())).toEqual({ token: TEST_TOKEN });
        clock += LOCAL_SESSION_RATE_WINDOW_MS - 1;
        expect(invoke(makeEvent())).toBeNull();
        clock += 1;
        expect(invoke(makeEvent())).toEqual({ token: TEST_TOKEN });
    });

    it("reads the current managed origin and token from the provider on every grant", () => {
        let clock = 0;
        let managed: { origin: string; token: string } | null = {
            origin: MANAGED_ORIGIN,
            token: TEST_TOKEN,
        };
        const { invoke } = install(() => managed, { now: () => clock });

        expect(invoke(makeEvent())).toEqual({ token: TEST_TOKEN });
        clock += LOCAL_SESSION_RATE_WINDOW_MS;
        const nextOrigin = "http://127.0.0.1:7482";
        managed = { origin: nextOrigin, token: "pophg_rotated_test" };
        expect(invoke(makeEvent(makeFrame(`${nextOrigin}/login`)))).toEqual({
            token: "pophg_rotated_test",
        });
        clock += LOCAL_SESSION_RATE_WINDOW_MS;
        managed = null;
        expect(invoke(makeEvent(makeFrame(`${nextOrigin}/login`)))).toBeNull();
    });
});
