import { vi } from "vitest";
import type {
    DesktopBridge,
    LocalOpenFolderResult,
    LocalServerState,
    LocalSettingsSetResult,
    LocalSettingsSnapshot,
    LocalSettingsUpdate,
    LocalTokenResult,
    ServerState,
} from "../../shared/bridge";
import type { ProductProfile } from "../../shared/product";

export const PRODUCT = "POP Harness";

export const TEST_TOKEN = "poph_loc_test_token_0123456789";

export const ALL_STEPS = ["check", "config", "migrate", "model", "token", "organization"] as const;

export function productProfile(overrides: Partial<ProductProfile> = {}): ProductProfile {
    return {
        schema: 1,
        id: "pop-harness",
        appId: "io.github.vallewillian-source.popharness",
        productName: PRODUCT,
        executableName: "pop-harness",
        description: "POP Harness Console desktop app",
        linuxCategory: "Network",
        server: { mode: "prompt", local: true },
        ...overrides,
    };
}

export function localServerState(overrides: Partial<LocalServerState> = {}): LocalServerState {
    return {
        status: "stopped",
        port: null,
        version: null,
        lastError: null,
        updatedAt: null,
        completedSteps: [],
        ...overrides,
    };
}

export function runningState(overrides: Partial<LocalServerState> = {}): LocalServerState {
    return localServerState({
        status: "running",
        port: 7480,
        version: "0.3.0",
        completedSteps: [...ALL_STEPS],
        ...overrides,
    });
}

export function serverState(overrides: Partial<ServerState> = {}): ServerState {
    return {
        profile: productProfile(),
        server: null,
        canCancel: false,
        locale: "en-US",
        logoDataUrl: null,
        local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
        ...overrides,
    };
}

export type SettingsOverrides = Omit<Partial<LocalSettingsSnapshot>, "setup"> & {
    setup?: Partial<LocalSettingsSnapshot["setup"]>;
};

export function settingsSnapshot(overrides: SettingsOverrides = {}): LocalSettingsSnapshot {
    const base: LocalSettingsSnapshot = {
        startAtLogin: true,
        keepRunning: true,
        setup: {
            organizationName: "My organization",
            departmentName: null,
            defaultLocale: "en-US",
            llmUrlBase: "https://api.openai.com/v1",
            llmModel: "gpt-4.1-mini",
            installModel: true,
            hasLlmKey: true,
        },
    };
    return {
        ...base,
        ...overrides,
        setup: { ...base.setup, ...(overrides.setup ?? {}) },
    };
}

function mergeSettings(settings: LocalSettingsSnapshot, update: LocalSettingsUpdate): LocalSettingsSnapshot {
    const setup = update.setup ?? {};
    return {
        startAtLogin: update.startAtLogin ?? settings.startAtLogin,
        keepRunning: update.keepRunning ?? settings.keepRunning,
        setup: {
            organizationName:
                setup.organizationName === undefined ? settings.setup.organizationName : setup.organizationName,
            departmentName: setup.departmentName === undefined ? settings.setup.departmentName : setup.departmentName,
            defaultLocale: setup.defaultLocale === undefined ? settings.setup.defaultLocale : setup.defaultLocale,
            llmUrlBase: setup.llmUrlBase === undefined ? settings.setup.llmUrlBase : setup.llmUrlBase,
            llmModel: setup.llmModel === undefined ? settings.setup.llmModel : setup.llmModel,
            installModel: setup.installModel ?? settings.setup.installModel,
            hasLlmKey: setup.llmApiKey === undefined ? settings.setup.hasLlmKey : setup.llmApiKey !== null,
        },
    };
}

export type BridgeOptions = {
    state?: ServerState;
    localState?: LocalServerState;
    settings?: LocalSettingsSnapshot;
    token?: LocalTokenResult;
    openFolder?: LocalOpenFolderResult;
};

export function installBridge(options: BridgeOptions = {}) {
    const state = options.state ?? serverState();
    const initialLocal = options.localState ?? localServerState();
    const initialSettings = options.settings ?? settingsSnapshot();
    let currentLocal = localServerState(initialLocal);
    let currentSettings = settingsSnapshot(initialSettings);
    const getServer = vi.fn(async (): Promise<ServerState> => state);
    const localStateFn = vi.fn(async (): Promise<LocalServerState> => localServerState(currentLocal));
    const localSettingsGet = vi.fn(async (): Promise<LocalSettingsSnapshot> => currentSettings);
    const localSettingsSet = vi.fn(async (update: LocalSettingsUpdate): Promise<LocalSettingsSetResult> => {
        currentSettings = mergeSettings(currentSettings, update);
        return { ok: true, settings: currentSettings };
    });
    const localStart = vi.fn(async (): Promise<LocalServerState> => {
        currentLocal = runningState({
            port: currentLocal.port ?? 7480,
            version: currentLocal.version ?? "0.3.0",
            completedSteps: [...ALL_STEPS],
        });
        return localServerState(currentLocal);
    });
    const localStop = vi.fn(async (): Promise<LocalServerState> => {
        currentLocal = localServerState({ ...currentLocal, status: "stopped", lastError: null });
        return localServerState(currentLocal);
    });
    const localRestart = vi.fn(async (): Promise<LocalServerState> => {
        currentLocal = runningState({
            port: currentLocal.port ?? 7480,
            version: currentLocal.version ?? "0.3.0",
            completedSteps: [...ALL_STEPS],
        });
        return localServerState(currentLocal);
    });
    const localRevealToken = vi.fn(async (): Promise<LocalTokenResult> =>
        options.token ?? { ok: true, token: TEST_TOKEN },
    );
    const localOpenFolder = vi.fn(async (): Promise<LocalOpenFolderResult> =>
        options.openFolder ?? { ok: true },
    );
    const choose = vi.fn(async (_choice: "local" | "remote"): Promise<void> => undefined);
    const bridge: DesktopBridge = {
        getServer,
        testServer: vi.fn(async () => ({ ok: true as const, productName: PRODUCT, loginUrl: "" })),
        saveServer: vi.fn(async (origin: string) => ({ ok: true as const, origin })),
        cancel: vi.fn(async () => undefined),
        retry: vi.fn(async () => ({ ok: true as const })),
        locale: vi.fn(async () => state.locale),
        localState: localStateFn,
        localCheck: vi.fn(async () => ({
            step: "check" as const,
            ok: true,
            skipped: false,
            cancelled: false,
            output: "",
            error: null,
            state: localServerState(),
        })),
        localRunStep: vi.fn(async () => ({
            step: "check" as const,
            ok: true,
            skipped: false,
            cancelled: false,
            output: "",
            error: null,
            state: localServerState(),
        })),
        localCancel: vi.fn(async () => undefined),
        localSettingsGet,
        localSettingsSet,
        localStart,
        localStop,
        localRestart,
        localRevealToken,
        localOpenFolder,
        choose,
        localTestLlm: vi.fn(async () => ({ ok: true as const, status: 200, modelCount: 1, ms: 12 })),
        backToChoice: vi.fn(async () => undefined),
    };
    window.desktop = bridge;
    return {
        bridge,
        getServer,
        localState: localStateFn,
        localSettingsGet,
        localSettingsSet,
        localStart,
        localStop,
        localRestart,
        localRevealToken,
        localOpenFolder,
        choose,
        setLocalState(next: LocalServerState) {
            currentLocal = localServerState(next);
        },
    };
}

export function installClipboard(writeText = vi.fn(async (_text: string): Promise<void> => undefined)) {
    Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: { writeText },
    });
    return writeText;
}

export function removeClipboard(): void {
    const value = (navigator as Navigator & { clipboard?: unknown }).clipboard;
    if (value !== undefined) {
        Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
    }
}
