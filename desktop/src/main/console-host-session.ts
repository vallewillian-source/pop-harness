import { CONSOLE_HOST_CHANNELS } from "../shared/bridge.js";

export const LOCAL_SESSION_RATE_WINDOW_MS = 1000;

export type ManagedLocalSession = {
    origin: string;
    token: string;
};

export type LocalSessionProvider = () => ManagedLocalSession | null;

export type LocalSessionSenderFrame = {
    url?: string;
    origin?: string;
    parent?: unknown;
    top?: unknown;
};

export type LocalSessionSender = {
    mainFrame?: unknown;
};

export type LocalSessionIpcEvent = {
    senderFrame?: LocalSessionSenderFrame | null;
    sender?: LocalSessionSender | null;
};

export interface LocalSessionIpcTarget {
    handle(
        channel: string,
        listener: (event: LocalSessionIpcEvent, ...args: unknown[]) => unknown,
    ): void;
}

export type LocalSessionOptions = {
    now?: () => number;
};

function parseManagedOrigin(value: unknown): string | null {
    if (typeof value !== "string" || value === "") {
        return null;
    }
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return null;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return null;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return null;
    }
    if (value !== parsed.origin) {
        return null;
    }
    return parsed.origin;
}

function frameOriginMatches(frame: LocalSessionSenderFrame, origin: string): boolean {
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
    if (parsed.origin !== origin) {
        return false;
    }
    if (frame.origin !== undefined && frame.origin !== origin) {
        return false;
    }
    return true;
}

function isTopFrame(
    event: LocalSessionIpcEvent | null | undefined,
): event is LocalSessionIpcEvent & {
    senderFrame: LocalSessionSenderFrame;
    sender: LocalSessionSender;
} {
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
    if (frame.parent !== null) {
        return false;
    }
    if (frame.top !== undefined && frame.top !== null && frame.top !== frame) {
        return false;
    }
    if (sender.mainFrame !== undefined && sender.mainFrame !== null && sender.mainFrame !== frame) {
        return false;
    }
    return true;
}

function readManagedSession(provider: LocalSessionProvider): ManagedLocalSession | null {
    let snapshot: ManagedLocalSession | null;
    try {
        snapshot = provider();
    } catch {
        return null;
    }
    if (snapshot === null || typeof snapshot !== "object") {
        return null;
    }
    const origin = parseManagedOrigin(snapshot.origin);
    if (origin === null) {
        return null;
    }
    if (typeof snapshot.token !== "string" || snapshot.token.trim() === "") {
        return null;
    }
    return { origin, token: snapshot.token };
}

export function register(
    ipcMain: LocalSessionIpcTarget,
    provider: LocalSessionProvider,
    options: LocalSessionOptions = {},
): void {
    const now = options.now ?? Date.now;
    let lastGrant: number | null = null;
    ipcMain.handle(CONSOLE_HOST_CHANNELS.localSession, (event) => {
        if (!isTopFrame(event)) {
            throw new Error("Untrusted IPC sender");
        }
        const managed = readManagedSession(provider);
        if (managed === null) {
            return null;
        }
        if (!frameOriginMatches(event.senderFrame, managed.origin)) {
            return null;
        }
        const time = now();
        if (lastGrant !== null && time - lastGrant < LOCAL_SESSION_RATE_WINDOW_MS) {
            return null;
        }
        lastGrant = time;
        return { token: managed.token };
    });
}
