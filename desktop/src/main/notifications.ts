import { appendFileSync, mkdirSync, statSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";
import { CONSOLE_HOST_CHANNELS } from "../shared/bridge.js";

export const NOTIFICATION_TITLE_MAX = 120;
export const NOTIFICATION_BODY_MAX = 240;
export const NOTIFICATION_URL_MAX = 2048;
export const NOTIFICATION_TAG_PATTERN = /^[A-Za-z0-9:_-]{1,64}$/;
export const NOTIFICATION_RATE_LIMIT = 10;
export const NOTIFICATION_RATE_WINDOW_MS = 10_000;
export const FAKE_NOTIFIER_ENV = "POPH_SMOKE_FAKE_NOTIFIER_LOG";
export const FAKE_NOTIFIER_FLAG = "--pop-smoke-notifier";
export const NOTIFIER_ICON_MAX_BYTES = 2 * 1024 * 1024;

export type NativeNotificationOptions = {
    title: string;
    body: string;
    tag: string;
    url: string;
    silent: boolean;
    icon?: string;
};

export interface NativeNotification {
    onClick(listener: () => void): void;
    onClose(listener: () => void): void;
    show(): void;
    close(): void;
}

export interface NotificationBackend {
    isSupported(): boolean;
    create(options: NativeNotificationOptions): NativeNotification;
}

export type NotificationSenderFrame = {
    url?: string;
    origin?: string;
    parent?: unknown;
    top?: unknown;
};

export type NotificationSender = {
    send(channel: string, ...args: unknown[]): void;
    isDestroyed?(): boolean;
    getURL?(): string;
    mainFrame?: unknown;
};

export type NotificationIpcEvent = {
    senderFrame?: NotificationSenderFrame | null;
    sender?: NotificationSender | null;
};

export interface NotificationIpcTarget {
    handle(channel: string, listener: (event: NotificationIpcEvent, ...args: unknown[]) => unknown): void;
}

export type ConsoleNotificationDeps = {
    backend: NotificationBackend;
    getServerOrigin: () => string | null;
    presentWindow: () => void;
    focusApp: () => void;
    flashWindow: () => void;
    platform: NodeJS.Platform;
    iconPath: string | null;
    now?: () => number;
};

export type ValidatedNotification = {
    title: string;
    body: string;
    tag: string;
    url: string;
    silent: boolean;
};

type LiveEntry = {
    notification: NativeNotification;
    sender: NotificationSender;
    url: string;
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseServerOrigin(serverOrigin: string | null): URL | null {
    if (typeof serverOrigin !== "string" || serverOrigin === "") {
        return null;
    }
    let parsed: URL;
    try {
        parsed = new URL(serverOrigin);
    } catch {
        return null;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return null;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return null;
    }
    if (serverOrigin !== parsed.origin) {
        return null;
    }
    return parsed;
}

export function isSameOriginNotificationPath(url: unknown, serverOrigin: string | null): url is string {
    if (typeof url !== "string" || url.length === 0 || url.length > NOTIFICATION_URL_MAX) {
        return false;
    }
    if (!url.startsWith("/") || url.startsWith("//")) {
        return false;
    }
    if (url.includes("\\") || /[\u0000-\u001f\u007f]/.test(url)) {
        return false;
    }
    const server = parseServerOrigin(serverOrigin);
    if (server === null) {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(url, server.origin);
    } catch {
        return false;
    }
    return parsed.origin === server.origin;
}

export function validateNotificationInput(
    input: unknown,
    serverOrigin: string | null,
): ValidatedNotification | null {
    if (!isRecord(input)) {
        return null;
    }
    const title = input["title"];
    if (typeof title !== "string" || title.length === 0 || title.length > NOTIFICATION_TITLE_MAX) {
        return null;
    }
    const body = input["body"];
    if (typeof body !== "string" || body.length > NOTIFICATION_BODY_MAX) {
        return null;
    }
    const tag = input["tag"];
    if (
        typeof tag !== "string" ||
        !NOTIFICATION_TAG_PATTERN.test(tag) ||
        /[\r\n]/.test(tag)
    ) {
        return null;
    }
    const url = input["url"];
    if (!isSameOriginNotificationPath(url, serverOrigin)) {
        return null;
    }
    const silent = input["silent"];
    if (silent !== undefined && typeof silent !== "boolean") {
        return null;
    }
    return { title, body, tag, url, silent: silent === true };
}

function frameMatchesServerOrigin(frame: NotificationSenderFrame, serverOrigin: string | null): boolean {
    const server = parseServerOrigin(serverOrigin);
    if (server === null) {
        return false;
    }
    if (typeof frame.url !== "string" || frame.url === "") {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(frame.url);
    } catch {
        return false;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    if (parsed.origin !== server.origin) {
        return false;
    }
    if (frame.origin !== undefined && frame.origin !== server.origin) {
        return false;
    }
    return true;
}

export function isTrustedNotificationSender(
    event: NotificationIpcEvent | null | undefined,
    serverOrigin: string | null,
): event is NotificationIpcEvent & { senderFrame: NotificationSenderFrame; sender: NotificationSender } {
    if (event === null || event === undefined) {
        return false;
    }
    const frame = event.senderFrame;
    const sender = event.sender;
    if (frame === null || frame === undefined || typeof frame !== "object") {
        return false;
    }
    if (sender === null || sender === undefined || typeof sender !== "object") {
        return false;
    }
    if (typeof sender.send !== "function") {
        return false;
    }
    if (frame.parent !== null) {
        return false;
    }
    if (frame.top !== undefined && frame.top !== null && frame.top !== frame) {
        return false;
    }
    if (sender.mainFrame !== undefined && sender.mainFrame !== null && sender.mainFrame !== frame) {
        return false;
    }
    return frameMatchesServerOrigin(frame, serverOrigin);
}

export function resolveNotificationIcon(profileDir: string): string | null {
    const path = join(profileDir, "icons", "icon.png");
    try {
        const info = statSync(path);
        if (!info.isFile() || info.size <= 0 || info.size > NOTIFIER_ICON_MAX_BYTES) {
            return null;
        }
    } catch {
        return null;
    }
    return path;
}

export function resolveFakeNotifierLogPath(options: {
    env: Record<string, string | undefined>;
    isPackaged: boolean;
    argv: readonly string[];
}): string | null {
    const raw = options.env[FAKE_NOTIFIER_ENV];
    if (typeof raw !== "string" || raw.trim() === "") {
        return null;
    }
    const smokeFlag = options.argv.includes(FAKE_NOTIFIER_FLAG);
    if (options.isPackaged && !smokeFlag) {
        return null;
    }
    if (!isAbsolute(raw) || raw.includes("\0")) {
        return null;
    }
    return raw;
}

export function configureAppUserModelId(
    platform: NodeJS.Platform,
    appId: string,
    setAppUserModelId: (appId: string) => void,
): boolean {
    if (platform !== "win32") {
        return false;
    }
    if (typeof appId !== "string" || appId.trim() === "") {
        return false;
    }
    setAppUserModelId(appId);
    return true;
}

export type FakeNotificationRecord = {
    type: "show" | "close" | "click";
    id: number;
    tag: string;
    title: string;
    body: string;
    url: string;
    silent: boolean;
    icon: string | null;
};

export type FakeNotificationBackend = NotificationBackend & {
    click(tag: string): boolean;
};

export function createFakeNotificationBackend(logPath: string): FakeNotificationBackend {
    mkdirSync(dirname(logPath), { recursive: true });
    let nextId = 0;
    const byTag = new Map<string, FakeNotification>();

    const record = (type: FakeNotificationRecord["type"], notification: FakeNotification): void => {
        const entry: FakeNotificationRecord = {
            type,
            id: notification.id,
            tag: notification.options.tag,
            title: notification.options.title,
            body: notification.options.body,
            url: notification.options.url,
            silent: notification.options.silent,
            icon: notification.options.icon ?? null,
        };
        appendFileSync(logPath, `${JSON.stringify(entry)}\n`, { mode: 0o600 });
    };

    class FakeNotification implements NativeNotification {
        readonly id = ++nextId;
        readonly clickListeners: Array<() => void> = [];
        readonly closeListeners: Array<() => void> = [];
        shown = false;
        closed = false;
        clicked = false;

        constructor(readonly options: NativeNotificationOptions) {}

        onClick(listener: () => void): void {
            this.clickListeners.push(listener);
        }

        onClose(listener: () => void): void {
            this.closeListeners.push(listener);
        }

        show(): void {
            if (this.shown || this.closed) {
                return;
            }
            this.shown = true;
            record("show", this);
        }

        close(): void {
            if (this.closed) {
                return;
            }
            this.closed = true;
            if (byTag.get(this.options.tag) === this) {
                byTag.delete(this.options.tag);
            }
            record("close", this);
            for (const listener of this.closeListeners.splice(0)) {
                listener();
            }
        }
    }

    return {
        isSupported: () => true,
        create(options: NativeNotificationOptions): NativeNotification {
            const notification = new FakeNotification(options);
            byTag.set(options.tag, notification);
            return notification;
        },
        click(tag: string): boolean {
            const notification = byTag.get(tag);
            if (notification === undefined || !notification.shown || notification.closed || notification.clicked) {
                return false;
            }
            notification.clicked = true;
            record("click", notification);
            for (const listener of notification.clickListeners.splice(0)) {
                listener();
            }
            return true;
        },
    };
}

export class ConsoleNotifications {
    private readonly live = new Map<string, LiveEntry>();
    private readonly rates = new WeakMap<NotificationSender, number[]>();
    private readonly now: () => number;

    constructor(private readonly deps: ConsoleNotificationDeps) {
        this.now = deps.now ?? Date.now;
    }

    register(ipcMain: NotificationIpcTarget): void {
        ipcMain.handle(CONSOLE_HOST_CHANNELS.isSupported, (event) => {
            this.assertTrustedSender(event);
            return this.deps.backend.isSupported();
        });
        ipcMain.handle(CONSOLE_HOST_CHANNELS.notify, (event, ...args) => {
            const trusted = this.assertTrustedSender(event);
            return this.notify(trusted.sender, args[0]);
        });
    }

    private assertTrustedSender(
        event: NotificationIpcEvent,
    ): NotificationIpcEvent & { senderFrame: NotificationSenderFrame; sender: NotificationSender } {
        if (!isTrustedNotificationSender(event, this.deps.getServerOrigin())) {
            throw new Error("Untrusted IPC sender");
        }
        return event;
    }

    private withinRateLimit(sender: NotificationSender): boolean {
        const now = this.now();
        const history = (this.rates.get(sender) ?? []).filter(
            (time) => now - time < NOTIFICATION_RATE_WINDOW_MS,
        );
        if (history.length >= NOTIFICATION_RATE_LIMIT) {
            this.rates.set(sender, history);
            return false;
        }
        history.push(now);
        this.rates.set(sender, history);
        return true;
    }

    private notify(sender: NotificationSender, input: unknown): boolean {
        const validated = validateNotificationInput(input, this.deps.getServerOrigin());
        if (validated === null) {
            return false;
        }
        if (!this.deps.backend.isSupported()) {
            return false;
        }
        if (!this.withinRateLimit(sender)) {
            return false;
        }
        let notification: NativeNotification;
        try {
            notification = this.deps.backend.create({
                title: validated.title,
                body: validated.body,
                tag: validated.tag,
                url: validated.url,
                silent: validated.silent,
                ...(this.deps.iconPath === null ? {} : { icon: this.deps.iconPath }),
            });
        } catch {
            return false;
        }
        const entry: LiveEntry = { notification, sender, url: validated.url };
        const previous = this.live.get(validated.tag);
        this.live.set(validated.tag, entry);
        if (previous !== undefined) {
            try {
                previous.notification.close();
            } catch {
                void 0;
            }
        }
        notification.onClick(() => this.activate(validated.tag, entry));
        notification.onClose(() => {
            if (this.live.get(validated.tag) === entry) {
                this.live.delete(validated.tag);
            }
        });
        try {
            notification.show();
        } catch {
            if (this.live.get(validated.tag) === entry) {
                this.live.delete(validated.tag);
            }
            try {
                notification.close();
            } catch {
                void 0;
            }
            return false;
        }
        return true;
    }

    private activate(tag: string, entry: LiveEntry): void {
        if (this.live.get(tag) !== entry) {
            return;
        }
        this.live.delete(tag);
        try {
            this.deps.presentWindow();
        } catch {
            void 0;
        }
        if (this.deps.platform === "darwin") {
            try {
                this.deps.focusApp();
            } catch {
                void 0;
            }
        }
        if (this.deps.platform === "win32") {
            try {
                this.deps.flashWindow();
            } catch {
                void 0;
            }
        }
        const sender = entry.sender;
        if (typeof sender.isDestroyed === "function" && sender.isDestroyed()) {
            return;
        }
        try {
            sender.send(CONSOLE_HOST_CHANNELS.activate, entry.url);
        } catch {
            void 0;
        }
    }
}
