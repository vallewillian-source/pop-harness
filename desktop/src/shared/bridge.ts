import type { ProductProfile } from "./product.js";

export type Locale = "en-US" | "pt-BR";

export const IPC_CHANNELS = {
    getServer: "desktop:get-server",
    testServer: "desktop:test-server",
    saveServer: "desktop:save-server",
    cancel: "desktop:cancel",
    retry: "desktop:retry",
    locale: "desktop:locale",
} as const;

export type IpcChannel = (typeof IPC_CHANNELS)[keyof typeof IPC_CHANNELS];

export type ProbeErrorCode =
    | "invalid_address"
    | "unreachable"
    | "timeout"
    | "tls_error"
    | "not_harness"
    | "invalid_response";

export type ProbeResult =
    | { ok: true; productName: string; loginUrl: string }
    | { ok: false; code: ProbeErrorCode };

export type SaveServerErrorCode = "invalid_address" | "not_prompt_mode" | "write_failed";

export type SaveServerResult = { ok: true; origin: string } | { ok: false; code: SaveServerErrorCode };

export type CancelAction = "back" | "change_server";

export type RetryResult = { ok: true } | { ok: false; code: ProbeErrorCode };

export type ServerState = {
    profile: ProductProfile;
    server: string | null;
    canCancel: boolean;
    locale: Locale;
    logoDataUrl: string | null;
};

export type BridgeRequests = {
    getServer: undefined;
    testServer: string;
    saveServer: string;
    cancel: CancelAction | undefined;
    retry: undefined;
    locale: undefined;
};

export type BridgeResponses = {
    getServer: ServerState;
    testServer: ProbeResult;
    saveServer: SaveServerResult;
    cancel: void;
    retry: RetryResult;
    locale: Locale;
};

export const CONSOLE_HOST_VERSION = 2;

export const CONSOLE_HOST_CHANNELS = {
    isSupported: "console-host:is-supported",
    notify: "console-host:notify",
    activate: "console-host:activate",
    localSession: "console-host:local-session",
} as const;

export type ConsoleHostChannel = (typeof CONSOLE_HOST_CHANNELS)[keyof typeof CONSOLE_HOST_CHANNELS];

export type ConsoleHostNotification = {
    title: string;
    body: string;
    tag: string;
    url: string;
    silent?: boolean;
};

export type ConsoleHostLocalSession = {
    token: string;
};

export interface ConsoleHostBridge {
    readonly version: typeof CONSOLE_HOST_VERSION;
    isSupported(): Promise<boolean>;
    notify(input: ConsoleHostNotification): Promise<boolean>;
    localSession(): Promise<ConsoleHostLocalSession | null>;
    onActivate(callback: (path: string) => void): () => void;
}

export interface DesktopBridge {
    getServer(): Promise<ServerState>;
    testServer(input: string): Promise<ProbeResult>;
    saveServer(origin: string): Promise<SaveServerResult>;
    cancel(action?: CancelAction): Promise<void>;
    retry(): Promise<RetryResult>;
    locale(): Promise<Locale>;
}

declare global {
    interface Window {
        desktop?: DesktopBridge;
        consoleHost?: ConsoleHostBridge;
    }
}
