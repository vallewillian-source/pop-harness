import { vi } from "vitest";
import type {
    DesktopBridge,
    LocalServerState,
    LocalSettingsSetResult,
    LocalSettingsSnapshot,
    LocalSettingsUpdate,
    LocalStepOutcome,
    ProvisionStepId,
    ServerState,
} from "../../shared/bridge";
import type { ProductProfile } from "../../shared/product";

export const PRODUCT = "POP Harness";

export const ALL_STEPS: readonly ProvisionStepId[] = [
    "check",
    "config",
    "migrate",
    "model",
    "token",
    "organization",
];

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

export function serverState(overrides: Partial<ServerState> = {}): ServerState {
    return {
        profile: productProfile(),
        server: null,
        canCancel: false,
        locale: "en-US",
        logoDataUrl: null,
        local: { enabled: true, serverKind: null, origin: "http://127.0.0.1:7480" },
        ...overrides,
    };
}

export type SettingsOverrides = Omit<Partial<LocalSettingsSnapshot>, "setup"> & {
    setup?: Partial<LocalSettingsSnapshot["setup"]>;
};

export function settingsSnapshot(overrides: SettingsOverrides = {}): LocalSettingsSnapshot {
    const base: LocalSettingsSnapshot = {
        startAtLogin: false,
        keepRunning: false,
        setup: {
            organizationName: null,
            departmentName: null,
            defaultLocale: null,
            llmUrlBase: null,
            llmModel: null,
            installModel: true,
            hasLlmKey: false,
        },
    };
    return {
        ...base,
        ...overrides,
        setup: { ...base.setup, ...(overrides.setup ?? {}) },
    };
}

export function stepOutcome(step: ProvisionStepId, overrides: Partial<LocalStepOutcome> = {}): LocalStepOutcome {
    return {
        step,
        ok: true,
        skipped: false,
        cancelled: false,
        output: "",
        error: null,
        state: localServerState({ completedSteps: [step] }),
        ...overrides,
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

export function installBridge(options: {
    state?: ServerState;
    localState?: LocalServerState;
    settings?: LocalSettingsSnapshot;
} = {}) {
    const state = options.state ?? serverState();
    const localState = options.localState ?? localServerState();
    const settings = options.settings ?? settingsSnapshot();
    let currentLocalState = localServerState(localState);
    const getServer = vi.fn(async (): Promise<ServerState> => state);
    const testServer = vi.fn(async () => ({ ok: true as const, productName: PRODUCT, loginUrl: "" }));
    const saveServer = vi.fn(async (origin: string) => ({ ok: true as const, origin }));
    const cancel = vi.fn(async (_action?: string) => undefined);
    const retry = vi.fn(async () => ({ ok: true as const }));
    const locale = vi.fn(async () => state.locale);
    const getLocalState = vi.fn(async (): Promise<LocalServerState> => localServerState(currentLocalState));
    const localCheck = vi.fn(async (): Promise<LocalStepOutcome> => {
        currentLocalState = localServerState({
            ...currentLocalState,
            port: currentLocalState.port ?? 7480,
            version: currentLocalState.version ?? "0.1.0",
            completedSteps: currentLocalState.completedSteps.includes("check")
                ? currentLocalState.completedSteps
                : [...currentLocalState.completedSteps, "check"],
        });
        return stepOutcome("check", {
            output: "poph 0.1.0\nport = 7480",
            state: localServerState(currentLocalState),
        });
    });
    const localRunStep = vi.fn(async (step: ProvisionStepId): Promise<LocalStepOutcome> => {
        const completed = currentLocalState.completedSteps.includes(step)
            ? currentLocalState.completedSteps
            : [...currentLocalState.completedSteps, step];
        currentLocalState = localServerState({ ...currentLocalState, completedSteps: completed });
        return stepOutcome(step, { state: localServerState(currentLocalState) });
    });
    const localCancel = vi.fn(async () => undefined);
    const localSettingsGet = vi.fn(async (): Promise<LocalSettingsSnapshot> => settings);
    const localSettingsSet = vi.fn(async (update: LocalSettingsUpdate): Promise<LocalSettingsSetResult> => ({
        ok: true,
        settings: mergeSettings(settings, update),
    }));
    const localStart = vi.fn(async (): Promise<LocalServerState> => {
        currentLocalState = localServerState({
            ...currentLocalState,
            status: "running",
            port: 7480,
            version: "0.1.0",
            completedSteps: [...ALL_STEPS],
            lastError: null,
        });
        return localServerState(currentLocalState);
    });
    const localStop = vi.fn(async (): Promise<LocalServerState> => {
        currentLocalState = localServerState({ ...currentLocalState, status: "stopped" });
        return localServerState(currentLocalState);
    });
    const localRestart = vi.fn(async (): Promise<LocalServerState> => localServerState(currentLocalState));
    const localRevealToken = vi.fn(async () => ({ ok: false as const, code: "token_unavailable" as const }));
    const localOpenFolder = vi.fn(async () => ({ ok: false as const, code: "open_failed" as const }));
    const choose = vi.fn(async (_choice: "local" | "remote"): Promise<void> => undefined);
    const localTestLlm = vi.fn(async () => ({ ok: true as const, status: 200, modelCount: 2, ms: 312 }));
    const backToChoice = vi.fn(async () => undefined);
    const bridge: DesktopBridge = {
        getServer,
        testServer,
        saveServer,
        cancel,
        retry,
        locale,
        localState: getLocalState,
        localCheck,
        localRunStep,
        localCancel,
        localSettingsGet,
        localSettingsSet,
        localStart,
        localStop,
        localRestart,
        localRevealToken,
        localOpenFolder,
        choose,
        localTestLlm,
        backToChoice,
    };
    window.desktop = bridge;
    return {
        bridge,
        getServer,
        testServer,
        saveServer,
        cancel,
        retry,
        locale,
        localState: getLocalState,
        localCheck,
        localRunStep,
        localCancel,
        localSettingsGet,
        localSettingsSet,
        localStart,
        localStop,
        localRestart,
        localRevealToken,
        localOpenFolder,
        choose,
        localTestLlm,
        backToChoice,
    };
}
