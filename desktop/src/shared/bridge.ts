import type { LocalServerState, ProvisionStepId } from "../main/local-server/types.js";
import type { ProductProfile } from "./product.js";

export type { LocalServerState, ProvisionStepId };

export type Locale = "en-US" | "pt-BR";

export const IPC_CHANNELS = {
    getServer: "desktop:get-server",
    testServer: "desktop:test-server",
    saveServer: "desktop:save-server",
    cancel: "desktop:cancel",
    retry: "desktop:retry",
    locale: "desktop:locale",
    localState: "desktop:local-state",
    localCheck: "local-check",
    localRunStep: "local-run-step",
    localCancel: "local-cancel",
    localSettingsGet: "local-settings-get",
    localSettingsSet: "local-settings-set",
    localStart: "local-start",
    localStop: "local-stop",
    localRestart: "local-restart",
    localRevealToken: "local-reveal-token",
    localOpenFolder: "local-open-folder",
    choose: "choose",
    localTestLlm: "desktop:local-test-llm",
    backToChoice: "desktop:back-to-choice",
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

export type ServerChoice = "local" | "remote";

export type LocalFolderKind = "data" | "logs";

export type LocalServerKind = "remote" | "local" | null;

export type LocalPreferences = {
    startAtLogin: boolean;
    keepRunning: boolean;
};

export type LocalSetupInput = {
    organizationName: string | null;
    departmentName: string | null;
    defaultLocale: string | null;
    llmUrlBase: string | null;
    llmModel: string | null;
    installModel: boolean;
    hasLlmKey: boolean;
};

export type LocalSettingsSnapshot = LocalPreferences & {
    setup: LocalSetupInput;
};

export type LocalSetupUpdate = {
    organizationName?: string | null;
    departmentName?: string | null;
    defaultLocale?: string | null;
    llmUrlBase?: string | null;
    llmModel?: string | null;
    installModel?: boolean;
    llmApiKey?: string | null;
};

export type LocalSettingsUpdate = {
    startAtLogin?: boolean;
    keepRunning?: boolean;
    setup?: LocalSetupUpdate;
};

export type LocalSettingsErrorCode = "invalid_settings" | "write_failed" | "secrets_unavailable";

export type LocalSettingsSetResult =
    | { ok: true; settings: LocalSettingsSnapshot }
    | { ok: false; code: LocalSettingsErrorCode };

export type LocalTokenErrorCode = "secrets_unavailable" | "token_unavailable";

export type LocalTokenResult = { ok: true; token: string } | { ok: false; code: LocalTokenErrorCode };

export type LocalOpenFolderResult = { ok: true } | { ok: false; code: "open_failed" };

export type LocalStepError = {
    code: string;
    message: string;
    step: ProvisionStepId;
};

export type LocalStepOutcome = {
    step: ProvisionStepId;
    ok: boolean;
    skipped: boolean;
    cancelled: boolean;
    output: string;
    error: LocalStepError | null;
    state: LocalServerState;
};

export type LocalLlmTestInput = {
    urlBase: string;
    model: string;
    apiKey?: string | null;
};

export type LocalLlmTestErrorCode = "invalid_url" | "timeout" | "unreachable" | "http_error";

export type LocalLlmTestResult =
    | { ok: true; status: number; modelCount: number | null; ms: number }
    | { ok: false; code: LocalLlmTestErrorCode; status?: number };

export type LocalViewState = {
    enabled: boolean;
    serverKind: LocalServerKind;
    origin: string | null;
};

export type ServerState = {
    profile: ProductProfile;
    server: string | null;
    canCancel: boolean;
    locale: Locale;
    logoDataUrl: string | null;
    local: LocalViewState;
};

export type BridgeRequests = {
    getServer: undefined;
    testServer: string;
    saveServer: string;
    cancel: CancelAction | undefined;
    retry: undefined;
    locale: undefined;
    localState: undefined;
    localCheck: undefined;
    localRunStep: ProvisionStepId;
    localCancel: undefined;
    localSettingsGet: undefined;
    localSettingsSet: LocalSettingsUpdate;
    localStart: undefined;
    localStop: undefined;
    localRestart: undefined;
    localRevealToken: undefined;
    localOpenFolder: LocalFolderKind;
    choose: ServerChoice;
    localTestLlm: LocalLlmTestInput;
    backToChoice: undefined;
};

export type BridgeResponses = {
    getServer: ServerState;
    testServer: ProbeResult;
    saveServer: SaveServerResult;
    cancel: void;
    retry: RetryResult;
    locale: Locale;
    localState: LocalServerState;
    localCheck: LocalStepOutcome;
    localRunStep: LocalStepOutcome;
    localCancel: void;
    localSettingsGet: LocalSettingsSnapshot;
    localSettingsSet: LocalSettingsSetResult;
    localStart: LocalServerState;
    localStop: LocalServerState;
    localRestart: LocalServerState;
    localRevealToken: LocalTokenResult;
    localOpenFolder: LocalOpenFolderResult;
    choose: void;
    localTestLlm: LocalLlmTestResult;
    backToChoice: void;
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
    localState(): Promise<LocalServerState>;
    localCheck(): Promise<LocalStepOutcome>;
    localRunStep(step: ProvisionStepId): Promise<LocalStepOutcome>;
    localCancel(): Promise<void>;
    localSettingsGet(): Promise<LocalSettingsSnapshot>;
    localSettingsSet(update: LocalSettingsUpdate): Promise<LocalSettingsSetResult>;
    localStart(): Promise<LocalServerState>;
    localStop(): Promise<LocalServerState>;
    localRestart(): Promise<LocalServerState>;
    localRevealToken(): Promise<LocalTokenResult>;
    localOpenFolder(kind: LocalFolderKind): Promise<LocalOpenFolderResult>;
    choose(choice: ServerChoice): Promise<void>;
    localTestLlm(input: LocalLlmTestInput): Promise<LocalLlmTestResult>;
    backToChoice(): Promise<void>;
}

declare global {
    interface Window {
        desktop?: DesktopBridge;
        consoleHost?: ConsoleHostBridge;
    }
}
