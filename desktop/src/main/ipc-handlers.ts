import {
    IPC_CHANNELS,
    type CancelAction,
    type Locale,
    type ProbeResult,
    type RetryResult,
    type SaveServerResult,
    type ServerState,
} from "../shared/bridge.js";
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
};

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
}
