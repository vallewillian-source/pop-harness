import {
    IPC_CHANNELS,
    type CancelAction,
    type LocalFolderKind,
    type LocalLlmTestInput,
    type LocalLlmTestResult,
    type LocalOpenFolderResult,
    type LocalServerState,
    type LocalSettingsSetResult,
    type LocalSettingsSnapshot,
    type LocalSettingsUpdate,
    type LocalStepOutcome,
    type LocalTokenResult,
    type Locale,
    type ProbeResult,
    type ProvisionStepId,
    type RetryResult,
    type SaveServerResult,
    type ServerChoice,
    type ServerState,
} from "../shared/bridge.js";
import { PROVISION_STEP_IDS } from "./local-server/types.js";
import {
    MAX_LLM_KEY,
    MAX_LLM_MODEL,
    MAX_LLM_URL,
    parseLocalSettingsUpdate,
} from "./local-server/controller.js";
import { APP_ORIGIN, isAppPageUrl } from "./constants.js";

export type IpcSenderFrame = {
    url?: string;
};

export type IpcInvokeEvent = {
    senderFrame: IpcSenderFrame | null | undefined;
};

export interface IpcMainTarget {
    handle(channel: string, listener: (event: IpcInvokeEvent, ...args: unknown[]) => unknown): void;
}

export type IpcHandlerController = {
    getServerState(): ServerState;
    testServer(input: string): Promise<ProbeResult> | ProbeResult;
    saveServer(origin: string): Promise<SaveServerResult> | SaveServerResult;
    cancel(action: CancelAction | undefined): void | Promise<void>;
    retry(): Promise<RetryResult> | RetryResult;
    localeValue(): Locale;
    getLocalState(): LocalServerState | Promise<LocalServerState>;
    checkLocal(): Promise<LocalStepOutcome> | LocalStepOutcome;
    runLocalStep(step: ProvisionStepId): Promise<LocalStepOutcome> | LocalStepOutcome;
    cancelLocal(): void | Promise<void>;
    getLocalSettings(): LocalSettingsSnapshot | Promise<LocalSettingsSnapshot>;
    setLocalSettings(update: LocalSettingsUpdate): LocalSettingsSetResult | Promise<LocalSettingsSetResult>;
    startLocal(): Promise<LocalServerState> | LocalServerState;
    stopLocal(): Promise<LocalServerState> | LocalServerState;
    restartLocal(): Promise<LocalServerState> | LocalServerState;
    revealLocalToken(): LocalTokenResult;
    openLocalFolder(kind: LocalFolderKind): Promise<LocalOpenFolderResult> | LocalOpenFolderResult;
    choose(choice: ServerChoice): Promise<void> | void;
    testLocalLlm(input: LocalLlmTestInput): Promise<LocalLlmTestResult> | LocalLlmTestResult;
    backToChoice(): Promise<void> | void;
};

function assertNoArgs(args: readonly unknown[]): void {
    if (args.length > 0) {
        throw new Error("Unexpected IPC arguments");
    }
}

function isProvisionStep(value: unknown): value is ProvisionStepId {
    return typeof value === "string" && PROVISION_STEP_IDS.includes(value as ProvisionStepId);
}

const LLM_TEST_KEYS = ["urlBase", "model", "apiKey"] as const;

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseLlmTestInput(value: unknown): LocalLlmTestInput | null {
    if (!isRecord(value)) {
        return null;
    }
    for (const key of Object.keys(value)) {
        if (!(LLM_TEST_KEYS as readonly string[]).includes(key)) {
            return null;
        }
    }
    const urlBase = value["urlBase"];
    const model = value["model"];
    const apiKey = value["apiKey"];
    if (
        typeof urlBase !== "string" ||
        urlBase.trim() === "" ||
        urlBase.length > MAX_LLM_URL ||
        urlBase.includes("\0")
    ) {
        return null;
    }
    if (typeof model !== "string" || model.trim() === "" || model.length > MAX_LLM_MODEL || model.includes("\0")) {
        return null;
    }
    if (
        apiKey !== undefined &&
        apiKey !== null &&
        (typeof apiKey !== "string" || apiKey.length > MAX_LLM_KEY || apiKey.includes("\0"))
    ) {
        return null;
    }
    return apiKey === undefined ? { urlBase, model } : { urlBase, model, apiKey };
}

export function isTrustedSenderFrame(frame: IpcSenderFrame | null | undefined, appOrigin: string = APP_ORIGIN): boolean {
    if (frame === null || frame === undefined) {
        return false;
    }
    if (typeof frame.url !== "string" || frame.url === "") {
        return false;
    }
    if (frame.url.includes("\\") || /(^|\/)\.\.?(\/|$)/.test(frame.url)) {
        return false;
    }
    if (/%(?:2e|2f|5c)/i.test(frame.url)) {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(appOrigin);
    } catch {
        return false;
    }
    if (parsed.protocol !== "app:") {
        return false;
    }
    if (!isAppPageUrl(frame.url)) {
        return false;
    }
    let candidate: URL;
    try {
        candidate = new URL(frame.url);
    } catch {
        return false;
    }
    if (candidate.protocol !== "app:" || candidate.host !== parsed.host) {
        return false;
    }
    if (candidate.username !== "" || candidate.password !== "") {
        return false;
    }
    return `${candidate.protocol}//${candidate.host}` === appOrigin;
}

function assertTrustedSender(event: IpcInvokeEvent, appOrigin: string): void {
    if (event === null || event === undefined || !isTrustedSenderFrame(event.senderFrame, appOrigin)) {
        throw new Error("Untrusted IPC sender");
    }
}

export function registerIpcHandlers(
    ipcMain: IpcMainTarget,
    controller: IpcHandlerController,
    appOrigin: string = APP_ORIGIN,
): void {
    ipcMain.handle(IPC_CHANNELS.getServer, (event: IpcInvokeEvent) => {
        assertTrustedSender(event, appOrigin);
        return controller.getServerState();
    });
    ipcMain.handle(IPC_CHANNELS.testServer, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        const input = args[0];
        if (typeof input !== "string") {
            return { ok: false, code: "invalid_address" } satisfies ProbeResult;
        }
        return controller.testServer(input);
    });
    ipcMain.handle(IPC_CHANNELS.saveServer, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        const origin = args[0];
        if (typeof origin !== "string") {
            return { ok: false, code: "invalid_address" } satisfies SaveServerResult;
        }
        return controller.saveServer(origin);
    });
    ipcMain.handle(IPC_CHANNELS.cancel, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        const action = args[0];
        if (action !== undefined && action !== "back" && action !== "change_server") {
            throw new Error("Invalid cancel action");
        }
        return controller.cancel(action);
    });
    ipcMain.handle(IPC_CHANNELS.retry, (event: IpcInvokeEvent) => {
        assertTrustedSender(event, appOrigin);
        return controller.retry();
    });
    ipcMain.handle(IPC_CHANNELS.locale, (event: IpcInvokeEvent) => {
        assertTrustedSender(event, appOrigin);
        return controller.localeValue();
    });
    ipcMain.handle(IPC_CHANNELS.localState, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.getLocalState();
    });
    ipcMain.handle(IPC_CHANNELS.localCheck, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.checkLocal();
    });
    ipcMain.handle(IPC_CHANNELS.localRunStep, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        if (args.length !== 1 || !isProvisionStep(args[0])) {
            throw new Error("Invalid provisioning step");
        }
        return controller.runLocalStep(args[0]);
    });
    ipcMain.handle(IPC_CHANNELS.localCancel, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.cancelLocal();
    });
    ipcMain.handle(IPC_CHANNELS.localSettingsGet, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.getLocalSettings();
    });
    ipcMain.handle(IPC_CHANNELS.localSettingsSet, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        if (args.length !== 1) {
            throw new Error("Invalid local settings");
        }
        const update = parseLocalSettingsUpdate(args[0]);
        if (update === null) {
            throw new Error("Invalid local settings");
        }
        return controller.setLocalSettings(update);
    });
    ipcMain.handle(IPC_CHANNELS.localStart, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.startLocal();
    });
    ipcMain.handle(IPC_CHANNELS.localStop, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.stopLocal();
    });
    ipcMain.handle(IPC_CHANNELS.localRestart, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.restartLocal();
    });
    ipcMain.handle(IPC_CHANNELS.localRevealToken, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.revealLocalToken();
    });
    ipcMain.handle(IPC_CHANNELS.localOpenFolder, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        const kind = args[0];
        if (args.length !== 1 || (kind !== "data" && kind !== "logs")) {
            throw new Error("Invalid folder kind");
        }
        return controller.openLocalFolder(kind);
    });
    ipcMain.handle(IPC_CHANNELS.choose, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        const choice = args[0];
        if (args.length !== 1 || (choice !== "local" && choice !== "remote")) {
            throw new Error("Invalid server choice");
        }
        return controller.choose(choice);
    });
    ipcMain.handle(IPC_CHANNELS.localTestLlm, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        if (args.length !== 1) {
            throw new Error("Invalid LLM test input");
        }
        const input = parseLlmTestInput(args[0]);
        if (input === null) {
            throw new Error("Invalid LLM test input");
        }
        return controller.testLocalLlm(input);
    });
    ipcMain.handle(IPC_CHANNELS.backToChoice, (event: IpcInvokeEvent, ...args: unknown[]) => {
        assertTrustedSender(event, appOrigin);
        assertNoArgs(args);
        return controller.backToChoice();
    });
}
