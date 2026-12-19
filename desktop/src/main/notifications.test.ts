import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { CONSOLE_HOST_CHANNELS } from "../shared/bridge.js";
import {
    configureAppUserModelId,
    ConsoleNotifications,
    createFakeNotificationBackend,
    FAKE_NOTIFIER_ENV,
    FAKE_NOTIFIER_FLAG,
    isSameOriginNotificationPath,
    isTrustedNotificationSender,
    MAX_LIVE_NOTIFICATIONS,
    resolveFakeNotifierLogPath,
    resolveNotificationIcon,
    validateNotificationInput,
    type FakeNotificationRecord,
    type NativeNotification,
    type NativeNotificationOptions,
    type NotificationBackend,
    type NotificationIpcEvent,
    type NotificationIpcTarget,
    type NotificationSender,
    type NotificationSenderFrame,
} from "./notifications.js";

const SERVER_ORIGIN = "http://127.0.0.1:43123";
const BUNDLED_ICON = "/app/resources/icons/icon.png";

type FakeNativeNotification = NativeNotification & {
    readonly options: NativeNotificationOptions;
    shown: boolean;
    closed: boolean;
    closeCount: number;
    click(): void;
    emitClose(): void;
    emitFailed(): void;
};

function makeBackend(supported: boolean = true) {
    const created: FakeNativeNotification[] = [];
    const backend: NotificationBackend = {
        isSupported: () => supported,
        create(options: NativeNotificationOptions): NativeNotification {
            const clickListeners: Array<() => void> = [];
            const closeListeners: Array<() => void> = [];
            const failedListeners: Array<() => void> = [];
            const notification: FakeNativeNotification = {
                options,
                shown: false,
                closed: false,
                closeCount: 0,
                onClick(listener) {
                    clickListeners.push(listener);
                },
                onClose(listener) {
                    closeListeners.push(listener);
                },
                onFailed(listener) {
                    failedListeners.push(listener);
                },
                show() {
                    notification.shown = true;
                },
                close() {
                    notification.closed = true;
                    notification.closeCount += 1;
                },
                click() {
                    for (const listener of [...clickListeners]) {
                        listener();
                    }
                },
                emitClose() {
                    for (const listener of [...closeListeners]) {
                        listener();
                    }
                },
                emitFailed() {
                    for (const listener of [...failedListeners]) {
                        listener();
                    }
                },
            };
            created.push(notification);
            return notification;
        },
    };
    return { backend, created };
}

function makeFrame(url: string = `${SERVER_ORIGIN}/inbox`): NotificationSenderFrame {
    const frame: NotificationSenderFrame & { parent: unknown; top: unknown } = {
        url,
        origin: new URL(url).origin,
        parent: null,
        top: null,
    };
    frame.top = frame;
    return frame;
}

function makeSender(frame: NotificationSenderFrame = makeFrame()) {
    const sent: Array<{ channel: string; args: unknown[] }> = [];
    const destroyedListeners: Array<() => void> = [];
    let destroyed = false;
    const sender: NotificationSender = {
        send(channel: string, ...args: unknown[]) {
            sent.push({ channel, args });
        },
        isDestroyed: () => destroyed,
        getURL: () => frame.url ?? "",
        mainFrame: frame,
        once(event: "destroyed", listener: () => void) {
            if (event === "destroyed") {
                destroyedListeners.push(listener);
            }
        },
    };
    return {
        sender,
        frame,
        sent,
        destroy() {
            destroyed = true;
        },
        emitDestroyed() {
            destroyed = true;
            for (const listener of destroyedListeners.splice(0)) {
                listener();
            }
        },
        navigate(url: string) {
            frame.url = url;
            frame.origin = new URL(url).origin;
        },
        setMainFrame(next: NotificationSenderFrame) {
            sender.mainFrame = next;
        },
    };
}

function makeEvent(frame?: NotificationSenderFrame, sender?: NotificationSender): NotificationIpcEvent {
    const built = makeSender(frame ?? makeFrame());
    return { senderFrame: built.frame, sender: sender ?? built.sender };
}

function setup(options: {
    supported?: boolean;
    serverOrigin?: string | null;
    platform?: NodeJS.Platform;
    iconPath?: string | null;
} = {}) {
    let serverOrigin: string | null = options.serverOrigin === undefined ? SERVER_ORIGIN : options.serverOrigin;
    let now = 1_000_000;
    const { backend, created } = makeBackend(options.supported ?? true);
    const events: string[] = [];
    const controller = new ConsoleNotifications({
        backend,
        getServerOrigin: () => serverOrigin,
        presentWindow: () => events.push("present"),
        focusApp: () => events.push("focus"),
        flashWindow: () => events.push("flash"),
        platform: options.platform ?? "linux",
        iconPath: options.iconPath === undefined ? BUNDLED_ICON : options.iconPath,
        now: () => now,
    });
    const handlers = new Map<string, (event: NotificationIpcEvent, ...args: unknown[]) => unknown>();
    const ipcMain: NotificationIpcTarget = {
        handle(channel, listener) {
            handlers.set(channel, listener);
        },
    };
    controller.register(ipcMain);
    return {
        handlers,
        created,
        events,
        setServerOrigin(value: string | null) {
            serverOrigin = value;
        },
        advance(ms: number) {
            now += ms;
        },
    };
}

function invoke(
    handlers: Map<string, (event: NotificationIpcEvent, ...args: unknown[]) => unknown>,
    channel: string,
    event: NotificationIpcEvent,
    ...args: unknown[]
): unknown {
    const handler = handlers.get(channel);
    if (handler === undefined) {
        throw new Error(`missing handler: ${channel}`);
    }
    return handler(event, ...args);
}

const VALID = {
    title: "New message",
    body: "Support queue",
    tag: "conversation:abc",
    url: "/inbox/conversation/abc",
    silent: false,
};

describe("validateNotificationInput", () => {
    it("accepts a valid payload and defaults silent to false", () => {
        expect(validateNotificationInput(VALID, SERVER_ORIGIN)).toEqual(VALID);
        expect(
            validateNotificationInput({ ...VALID, silent: undefined }, SERVER_ORIGIN),
        ).toEqual({ ...VALID, silent: false });
        expect(validateNotificationInput({ ...VALID, silent: true }, SERVER_ORIGIN)?.silent).toBe(true);
    });

    it("accepts the maximum title and body lengths", () => {
        const title = "t".repeat(120);
        const body = "b".repeat(240);
        const parsed = validateNotificationInput({ ...VALID, title, body }, SERVER_ORIGIN);
        expect(parsed?.title).toBe(title);
        expect(parsed?.body).toBe(body);
    });

    const invalidRows: Array<[string, unknown]> = [
        ["null input", null],
        ["array input", []],
        ["string input", "hello"],
        ["missing title", { ...VALID, title: undefined }],
        ["empty title", { ...VALID, title: "" }],
        ["long title", { ...VALID, title: "t".repeat(121) }],
        ["missing body", { ...VALID, body: undefined }],
        ["long body", { ...VALID, body: "b".repeat(241) }],
        ["missing tag", { ...VALID, tag: undefined }],
        ["empty tag", { ...VALID, tag: "" }],
        ["long tag", { ...VALID, tag: "a".repeat(65) }],
        ["tag with space", { ...VALID, tag: "bad tag" }],
        ["tag with slash", { ...VALID, tag: "bad/tag" }],
        ["tag with dot", { ...VALID, tag: "bad.tag" }],
        ["tag with newline", { ...VALID, tag: "tag\n" }],
        ["missing url", { ...VALID, url: undefined }],
        ["empty url", { ...VALID, url: "" }],
        ["url without slash", { ...VALID, url: "inbox" }],
        ["protocol-relative url", { ...VALID, url: "//evil.example/inbox" }],
        ["http url", { ...VALID, url: "http://127.0.0.1:43123/inbox" }],
        ["https url", { ...VALID, url: "https://127.0.0.1:43123/inbox" }],
        ["javascript url", { ...VALID, url: "javascript:alert(1)" }],
        ["backslash url", { ...VALID, url: "/\\evil.example" }],
        ["control url", { ...VALID, url: "/inbox\nnext" }],
        ["long url", { ...VALID, url: `/${"a".repeat(2048)}` }],
        ["non-boolean silent", { ...VALID, silent: "yes" }],
    ];

    it.each(invalidRows)("rejects %s", (_name, input) => {
        expect(validateNotificationInput(input, SERVER_ORIGIN)).toBeNull();
    });

    it("rejects every url when no server origin is configured", () => {
        expect(validateNotificationInput(VALID, null)).toBeNull();
        expect(validateNotificationInput(VALID, "not an origin")).toBeNull();
        expect(validateNotificationInput(VALID, "app://local")).toBeNull();
        expect(validateNotificationInput(VALID, "http://127.0.0.1:43123/")).toBeNull();
    });

    it("checks same-origin paths", () => {
        expect(isSameOriginNotificationPath("/", SERVER_ORIGIN)).toBe(true);
        expect(isSameOriginNotificationPath("/inbox?x=1#y", SERVER_ORIGIN)).toBe(true);
        expect(isSameOriginNotificationPath("//evil.example", SERVER_ORIGIN)).toBe(false);
        expect(isSameOriginNotificationPath("http://127.0.0.1:43123/inbox", SERVER_ORIGIN)).toBe(false);
    });
});

describe("isTrustedNotificationSender", () => {
    it("accepts the top frame on the configured server origin", () => {
        const event = makeEvent();
        expect(isTrustedNotificationSender(event, SERVER_ORIGIN)).toBe(true);
        expect(isTrustedNotificationSender(makeEvent(makeFrame(`${SERVER_ORIGIN}/login?x=1`)), SERVER_ORIGIN)).toBe(true);
    });

    it("rejects bad origins, frames and senders", () => {
        const event = makeEvent();
        expect(isTrustedNotificationSender(event, null)).toBe(false);
        expect(isTrustedNotificationSender(event, "http://127.0.0.1:43124")).toBe(false);
        expect(isTrustedNotificationSender(null, SERVER_ORIGIN)).toBe(false);
        expect(isTrustedNotificationSender({ senderFrame: null, sender: event.sender }, SERVER_ORIGIN)).toBe(false);
        expect(isTrustedNotificationSender({ senderFrame: event.senderFrame, sender: null }, SERVER_ORIGIN)).toBe(false);
        expect(
            isTrustedNotificationSender(
                {
                    senderFrame: { url: "https://evil.example/inbox", origin: "https://evil.example", parent: null },
                    sender: event.sender,
                },
                SERVER_ORIGIN,
            ),
        ).toBe(false);
        expect(
            isTrustedNotificationSender(
                {
                    senderFrame: { url: `http://user:pass@127.0.0.1:43123/inbox`, parent: null },
                    sender: event.sender,
                },
                SERVER_ORIGIN,
            ),
        ).toBe(false);
        expect(
            isTrustedNotificationSender(
                {
                    senderFrame: { url: "app://local/connect.html", origin: "app://local", parent: null },
                    sender: event.sender,
                },
                SERVER_ORIGIN,
            ),
        ).toBe(false);
    });

    it("rejects iframe senders and non-top frames", () => {
        const base = makeFrame();
        const iframeParent = makeFrame();
        const iframe: NotificationSenderFrame = {
            url: `${SERVER_ORIGIN}/inbox`,
            origin: SERVER_ORIGIN,
            parent: iframeParent,
            top: iframeParent,
        };
        const sender = makeSender(base).sender;
        expect(
            isTrustedNotificationSender({ senderFrame: iframe, sender }, SERVER_ORIGIN),
        ).toBe(false);
        const wrongTop = { ...makeFrame(), top: {} };
        expect(
            isTrustedNotificationSender({ senderFrame: wrongTop, sender }, SERVER_ORIGIN),
        ).toBe(false);
        const mainFrameMismatch: NotificationSenderFrame = makeFrame();
        expect(
            isTrustedNotificationSender(
                {
                    senderFrame: mainFrameMismatch,
                    sender: { ...sender, mainFrame: makeFrame() },
                },
                SERVER_ORIGIN,
            ),
        ).toBe(false);
        const frameOriginMismatch: NotificationSenderFrame = { ...makeFrame(), origin: "https://evil.example" };
        expect(
            isTrustedNotificationSender({ senderFrame: frameOriginMismatch, sender }, SERVER_ORIGIN),
        ).toBe(false);
    });
});

describe("ConsoleNotifications IPC", () => {
    it("registers only the isSupported and notify channels", () => {
        const { handlers } = setup();
        expect([...handlers.keys()].sort()).toEqual(
            [CONSOLE_HOST_CHANNELS.isSupported, CONSOLE_HOST_CHANNELS.notify].sort(),
        );
    });

    it("isSupported reports the backend value for a trusted sender", () => {
        const supported = setup({ supported: true });
        expect(invoke(supported.handlers, CONSOLE_HOST_CHANNELS.isSupported, makeEvent())).toBe(true);
        const unsupported = setup({ supported: false });
        expect(invoke(unsupported.handlers, CONSOLE_HOST_CHANNELS.isSupported, makeEvent())).toBe(false);
    });

    it("rejects untrusted senders on both channels", () => {
        const { handlers } = setup();
        const badOrigin = makeEvent(makeFrame("https://evil.example/inbox"));
        const iframeFrame: NotificationSenderFrame = {
            url: `${SERVER_ORIGIN}/inbox`,
            origin: SERVER_ORIGIN,
            parent: makeFrame(),
            top: makeFrame(),
        };
        const iframe = makeEvent(iframeFrame);
        for (const channel of [CONSOLE_HOST_CHANNELS.isSupported, CONSOLE_HOST_CHANNELS.notify]) {
            expect(() => invoke(handlers, channel, badOrigin, VALID)).toThrow("Untrusted IPC sender");
            expect(() => invoke(handlers, channel, iframe, VALID)).toThrow("Untrusted IPC sender");
        }
        const noOrigin = setup({ serverOrigin: null });
        expect(() => invoke(noOrigin.handlers, CONSOLE_HOST_CHANNELS.notify, makeEvent(), VALID)).toThrow(
            "Untrusted IPC sender",
        );
    });

    it("shows a valid notification with the bundled icon and ignores payload icons", () => {
        const { handlers, created, events } = setup();
        const result = invoke(
            handlers,
            CONSOLE_HOST_CHANNELS.notify,
            makeEvent(),
            { ...VALID, icon: "https://evil.example/icon.png" },
        );
        expect(result).toBe(true);
        expect(created).toHaveLength(1);
        expect(created[0]!.options).toEqual({
            title: VALID.title,
            body: VALID.body,
            tag: VALID.tag,
            url: VALID.url,
            silent: false,
            icon: BUNDLED_ICON,
        });
        expect(created[0]!.shown).toBe(true);
        expect(events).toEqual([]);
    });

    it("omits the icon when no bundled product icon is configured", () => {
        const { handlers, created } = setup({ iconPath: null });
        expect(invoke(handlers, CONSOLE_HOST_CHANNELS.notify, makeEvent(), VALID)).toBe(true);
        expect(created[0]!.options.icon).toBeUndefined();
    });

    it("returns false and creates nothing for invalid payloads", () => {
        const { handlers, created } = setup();
        const badInputs: unknown[] = [
            { ...VALID, title: "t".repeat(121) },
            { ...VALID, body: "b".repeat(241) },
            { ...VALID, tag: "bad tag" },
            { ...VALID, tag: "a".repeat(65) },
            { ...VALID, url: "//evil.example/inbox" },
            { ...VALID, url: "http://127.0.0.1:43123/inbox" },
            { ...VALID, url: "javascript:alert(1)" },
            null,
        ];
        for (const input of badInputs) {
            expect(invoke(handlers, CONSOLE_HOST_CHANNELS.notify, makeEvent(), input)).toBe(false);
        }
        expect(created).toHaveLength(0);
    });

    it("returns false when the backend is unsupported", () => {
        const { handlers, created } = setup({ supported: false });
        expect(invoke(handlers, CONSOLE_HOST_CHANNELS.notify, makeEvent(), VALID)).toBe(false);
        expect(created).toHaveLength(0);
    });

    it("rate limits at ten notifications per ten seconds per sender", () => {
        const { handlers, created, advance } = setup();
        const first = makeEvent();
        for (let index = 0; index < 10; index += 1) {
            expect(
                invoke(handlers, CONSOLE_HOST_CHANNELS.notify, first, { ...VALID, tag: `conversation:${index}` }),
            ).toBe(true);
        }
        expect(created).toHaveLength(10);
        expect(
            invoke(handlers, CONSOLE_HOST_CHANNELS.notify, first, { ...VALID, tag: "conversation:over" }),
        ).toBe(false);
        expect(created).toHaveLength(10);
        const second = makeEvent();
        expect(
            invoke(handlers, CONSOLE_HOST_CHANNELS.notify, second, { ...VALID, tag: "conversation:other" }),
        ).toBe(true);
        advance(9_999);
        expect(
            invoke(handlers, CONSOLE_HOST_CHANNELS.notify, first, { ...VALID, tag: "conversation:still-over" }),
        ).toBe(false);
        advance(1);
        expect(
            invoke(handlers, CONSOLE_HOST_CHANNELS.notify, first, { ...VALID, tag: "conversation:recovered" }),
        ).toBe(true);
    });

    it("replaces the live notification for the same tag", () => {
        const { handlers, created } = setup();
        const source = makeSender();
        const event = { senderFrame: source.frame, sender: source.sender };
        expect(invoke(handlers, CONSOLE_HOST_CHANNELS.notify, event, { ...VALID, title: "First" })).toBe(true);
        expect(
            invoke(handlers, CONSOLE_HOST_CHANNELS.notify, event, { ...VALID, title: "Second", url: "/inbox/2" }),
        ).toBe(true);
        expect(created).toHaveLength(2);
        expect(created[0]!.closed).toBe(true);
        expect(created[1]!.closed).toBe(false);
        created[0]!.click();
        expect(source.sent).toEqual([]);
        created[1]!.click();
        expect(source.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/2"] }]);
    });

    it("sends activate only to the notification sender webContents", () => {
        const { handlers, created } = setup();
        const first = makeSender();
        const second = makeSender();
        invoke(
            handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: first.frame, sender: first.sender },
            { ...VALID, tag: "conversation:a", url: "/inbox/a" },
        );
        invoke(
            handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: second.frame, sender: second.sender },
            { ...VALID, tag: "conversation:b", url: "/inbox/b" },
        );
        expect(created).toHaveLength(2);
        created[0]!.click();
        expect(first.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/a"] }]);
        expect(second.sent).toEqual([]);
        created[1]!.click();
        expect(second.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/b"] }]);
    });
});

describe("ConsoleNotifications click behavior", () => {
    function triggerClick(options: { platform?: NodeJS.Platform; iconPath?: string | null } = {}) {
        const state = setup(options);
        const first = makeSender(makeFrame(`${SERVER_ORIGIN}/inbox`));
        const second = makeSender(makeFrame(`${SERVER_ORIGIN}/inbox`));
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: first.frame, sender: first.sender },
            { ...VALID, tag: "conversation:a", url: "/inbox/a" },
        );
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: second.frame, sender: second.sender },
            { ...VALID, tag: "conversation:b", url: "/inbox/b" },
        );
        return { ...state, first, second };
    }

    it("presents the window and sends the path to the sender webContents only", () => {
        const state = triggerClick({ platform: "linux" });
        state.created[0]!.click();
        expect(state.events).toEqual(["present"]);
        expect(state.first.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/a"] }]);
        expect(state.second.sent).toEqual([]);
    });

    it("ignores clicks from a replaced notification", () => {
        const state = triggerClick();
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: state.first.frame, sender: state.first.sender },
            { ...VALID, tag: "conversation:a", url: "/inbox/a2" },
        );
        expect(state.created).toHaveLength(3);
        state.created[0]!.click();
        expect(state.first.sent).toEqual([]);
        state.created[2]!.click();
        expect(state.first.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/a2"] }]);
    });

    it("focuses the app on macOS and flashes the window on Windows", () => {
        const mac = triggerClick({ platform: "darwin" });
        mac.created[0]!.click();
        expect(mac.events).toEqual(["present", "focus"]);
        const win = triggerClick({ platform: "win32" });
        win.created[0]!.click();
        expect(win.events).toEqual(["present", "flash"]);
    });

    it("skips the activate message when the sender was destroyed", () => {
        const state = triggerClick();
        state.first.destroy();
        state.created[0]!.click();
        expect(state.events).toEqual([]);
        expect(state.first.sent).toEqual([]);
    });

    it("discards activation after the webContents navigates to another origin", () => {
        const state = triggerClick();
        state.first.navigate("https://login.example/inbox");
        state.created[0]!.click();
        expect(state.events).toEqual([]);
        expect(state.first.sent).toEqual([]);
        expect(state.created[0]!.closed).toBe(true);
    });

    it("discards activation when the live main frame changes", () => {
        const state = triggerClick();
        state.first.setMainFrame(makeFrame(`${SERVER_ORIGIN}/inbox`));
        state.created[0]!.click();
        expect(state.events).toEqual([]);
        expect(state.first.sent).toEqual([]);
    });

    it("discards activation when the configured server origin changes", () => {
        const state = triggerClick();
        state.setServerOrigin("https://other.example");
        state.created[0]!.click();
        expect(state.events).toEqual([]);
        expect(state.first.sent).toEqual([]);
    });

    it("activates after a same-origin navigation", () => {
        const state = triggerClick();
        state.first.navigate(`${SERVER_ORIGIN}/other`);
        state.created[0]!.click();
        expect(state.events).toEqual(["present"]);
        expect(state.first.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/a"] }]);
    });

    it("ignores late close, failed and click callbacks from a replaced notification", () => {
        const state = setup();
        const source = makeSender();
        const event = { senderFrame: source.frame, sender: source.sender };
        invoke(state.handlers, CONSOLE_HOST_CHANNELS.notify, event, { ...VALID, tag: "conversation:late", url: "/inbox/one" });
        invoke(state.handlers, CONSOLE_HOST_CHANNELS.notify, event, {
            ...VALID,
            tag: "conversation:late",
            url: "/inbox/two",
        });
        expect(state.created).toHaveLength(2);
        state.created[0]!.emitClose();
        state.created[0]!.emitFailed();
        state.created[0]!.click();
        expect(source.sent).toEqual([]);
        expect(state.events).toEqual([]);
        state.created[1]!.click();
        expect(source.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/two"] }]);
    });

    it("drops and closes a notification when the failed event fires", () => {
        const state = setup();
        const source = makeSender();
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: source.frame, sender: source.sender },
            { ...VALID, tag: "conversation:failed" },
        );
        expect(state.created).toHaveLength(1);
        state.created[0]!.emitFailed();
        expect(state.created[0]!.closed).toBe(true);
        state.created[0]!.click();
        expect(state.events).toEqual([]);
        expect(source.sent).toEqual([]);
    });

    it("bounds never-closed notifications and closes evicted entries", () => {
        const state = setup();
        const source = makeSender();
        const total = MAX_LIVE_NOTIFICATIONS + 3;
        for (let index = 0; index < total; index += 1) {
            state.advance(10_000);
            invoke(
                state.handlers,
                CONSOLE_HOST_CHANNELS.notify,
                { senderFrame: source.frame, sender: source.sender },
                { ...VALID, tag: `conversation:many-${index}`, url: `/inbox/many-${index}` },
            );
        }
        expect(state.created).toHaveLength(total);
        expect(state.created.filter((notification) => !notification.closed)).toHaveLength(MAX_LIVE_NOTIFICATIONS);
        for (let index = 0; index < 3; index += 1) {
            expect(state.created[index]!.closed).toBe(true);
        }
        state.created[0]!.click();
        expect(source.sent).toEqual([]);
        state.created[total - 1]!.click();
        expect(source.sent).toEqual([
            { channel: CONSOLE_HOST_CHANNELS.activate, args: [`/inbox/many-${total - 1}`] },
        ]);
    });

    it("releases retained notifications when the sender is destroyed", () => {
        const state = setup();
        const first = makeSender();
        const second = makeSender();
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: first.frame, sender: first.sender },
            { ...VALID, tag: "conversation:first-a", url: "/inbox/first-a" },
        );
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: first.frame, sender: first.sender },
            { ...VALID, tag: "conversation:first-b", url: "/inbox/first-b" },
        );
        invoke(
            state.handlers,
            CONSOLE_HOST_CHANNELS.notify,
            { senderFrame: second.frame, sender: second.sender },
            { ...VALID, tag: "conversation:second", url: "/inbox/second" },
        );
        expect(state.created).toHaveLength(3);
        first.emitDestroyed();
        expect(state.created[0]!.closed).toBe(true);
        expect(state.created[1]!.closed).toBe(true);
        expect(state.created[2]!.closed).toBe(false);
        state.created[0]!.click();
        expect(first.sent).toEqual([]);
        expect(state.events).toEqual([]);
        state.created[2]!.click();
        expect(state.events).toEqual(["present"]);
        expect(second.sent).toEqual([{ channel: CONSOLE_HOST_CHANNELS.activate, args: ["/inbox/second"] }]);
    });
});

describe("platform configuration", () => {
    it("sets the app user model id on win32 only", () => {
        const seen: string[] = [];
        expect(
            configureAppUserModelId("win32", "io.github.vallewillian-source.popharness", (value) => seen.push(value)),
        ).toBe(true);
        expect(seen).toEqual(["io.github.vallewillian-source.popharness"]);
        for (const platform of ["linux", "darwin", "freebsd"] as NodeJS.Platform[]) {
            expect(
                configureAppUserModelId(platform, "io.github.vallewillian-source.popharness", (value) =>
                    seen.push(value),
                ),
            ).toBe(false);
        }
        expect(configureAppUserModelId("win32", "  ", (value) => seen.push(value))).toBe(false);
        expect(seen).toEqual(["io.github.vallewillian-source.popharness"]);
    });

    it("resolves the bundled product icon only", () => {
        const root = mkdtempSync(join(tmpdir(), "poph-notification-icon-"));
        try {
            expect(resolveNotificationIcon(root)).toBeNull();
            const icons = join(root, "icons");
            mkdirSync(icons);
            expect(resolveNotificationIcon(root)).toBeNull();
            writeFileSync(join(icons, "icon.png"), "");
            expect(resolveNotificationIcon(root)).toBeNull();
            writeFileSync(join(icons, "icon.png"), "png-bytes");
            expect(resolveNotificationIcon(root)).toBe(join(icons, "icon.png"));
            writeFileSync(join(icons, "icon.png"), Buffer.alloc(2 * 1024 * 1024 + 1));
            expect(resolveNotificationIcon(root)).toBeNull();
        } finally {
            rmSync(root, { recursive: true, force: true });
        }
    });
});

describe("fake notifier guard and sink", () => {
    it("requires the smoke env var and an unpackaged app or smoke flag", () => {
        const logPath = "/tmp/poph-smoke/notifier.log";
        expect(resolveFakeNotifierLogPath({ env: {}, isPackaged: false, argv: [] })).toBeNull();
        expect(
            resolveFakeNotifierLogPath({ env: { [FAKE_NOTIFIER_ENV]: "" }, isPackaged: false, argv: [] }),
        ).toBeNull();
        expect(
            resolveFakeNotifierLogPath({ env: { [FAKE_NOTIFIER_ENV]: "relative.log" }, isPackaged: false, argv: [] }),
        ).toBeNull();
        expect(
            resolveFakeNotifierLogPath({ env: { [FAKE_NOTIFIER_ENV]: logPath }, isPackaged: false, argv: [] }),
        ).toBe(logPath);
        expect(
            resolveFakeNotifierLogPath({ env: { [FAKE_NOTIFIER_ENV]: logPath }, isPackaged: true, argv: [] }),
        ).toBeNull();
        expect(
            resolveFakeNotifierLogPath({
                env: { [FAKE_NOTIFIER_ENV]: logPath },
                isPackaged: true,
                argv: [FAKE_NOTIFIER_FLAG],
            }),
        ).toBe(logPath);
    });

    it("records show, click and close events and simulates clicks", () => {
        const root = mkdtempSync(join(tmpdir(), "poph-fake-notifier-"));
        try {
            const logPath = join(root, "notifier.log");
            const backend = createFakeNotificationBackend(logPath);
            expect(backend.isSupported()).toBe(true);
            expect(backend.click("conversation:1")).toBe(false);
            const notification = backend.create({
                title: "Hello",
                body: "Queue",
                tag: "conversation:1",
                url: "/inbox/1",
                silent: true,
                icon: BUNDLED_ICON,
            });
            const clicks: number[] = [];
            notification.onClick(() => clicks.push(1));
            notification.show();
            expect(backend.click("conversation:1")).toBe(true);
            expect(backend.click("conversation:1")).toBe(false);
            expect(clicks).toEqual([1]);
            notification.close();
            const failed = backend.create({
                title: "Failed",
                body: "Queue",
                tag: "conversation:2",
                url: "/inbox/2",
                silent: false,
            });
            failed.show();
            expect(backend.fail("conversation:2")).toBe(true);
            expect(backend.fail("conversation:2")).toBe(false);
            expect(backend.click("conversation:2")).toBe(false);
            const records = readFileSync(logPath, "utf8")
                .trim()
                .split("\n")
                .map((line) => JSON.parse(line) as FakeNotificationRecord);
            expect(records.map((record) => record.type)).toEqual(["show", "click", "close", "show", "failed"]);
            expect(records[0]).toMatchObject({
                tag: "conversation:1",
                title: "Hello",
                body: "Queue",
                url: "/inbox/1",
                silent: true,
                icon: BUNDLED_ICON,
            });
        } finally {
            rmSync(root, { recursive: true, force: true });
        }
    });
});
