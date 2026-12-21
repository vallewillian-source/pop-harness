import type { ConsoleHostBridge, DesktopBridge } from "../../../desktop/src/shared/bridge.js";
import { createConsoleHostBridge } from "./console-host-bridge.js";
import { createDesktopBridge } from "./desktop-bridge.js";
import type { InvokeApi, TauriWindow } from "./invoke.js";
import { createInvokeApi } from "./invoke.js";

export const TAURI_APP_ORIGIN = "tauri://localhost";
export const WINDOWS_APP_ORIGIN = "http://tauri.localhost";

export const SERVER_ORIGIN_GLOBAL = "__POPH_SERVER_ORIGIN__";

export type BridgeWindow = TauriWindow & {
    location: { origin: string };
    desktop?: DesktopBridge;
    consoleHost?: ConsoleHostBridge;
    [SERVER_ORIGIN_GLOBAL]?: unknown;
};

export type BridgeInstall = {
    desktop: boolean;
    consoleHost: boolean;
};

export function normalizeServerOrigin(value: unknown): string | null {
    if (typeof value !== "string") {
        return null;
    }
    const trimmed = value.trim();
    if (trimmed.length === 0) {
        return null;
    }
    try {
        return new URL(trimmed).origin;
    } catch {
        return trimmed.replace(/\/+$/, "");
    }
}

export function isAppOrigin(origin: string): boolean {
    return origin === TAURI_APP_ORIGIN || origin === WINDOWS_APP_ORIGIN;
}

export function installBridges(
    win: BridgeWindow,
    api: InvokeApi,
    serverOrigin: unknown,
): BridgeInstall {
    if (isAppOrigin(win.location.origin)) {
        win.desktop = createDesktopBridge(api);
        return { desktop: true, consoleHost: false };
    }
    const configured = normalizeServerOrigin(serverOrigin);
    if (configured !== null && win.location.origin === configured) {
        win.consoleHost = createConsoleHostBridge(api);
        return { desktop: false, consoleHost: true };
    }
    return { desktop: false, consoleHost: false };
}

export function renderBridgeInitScript(serverOrigin: string | null, bundleSource: string): string {
    const prefix = `window.${SERVER_ORIGIN_GLOBAL}=${JSON.stringify(serverOrigin)};`;
    return `${prefix}\n${bundleSource}`;
}

const globalWindow = globalThis as { window?: BridgeWindow };

if (globalWindow.window !== undefined) {
    const win = globalWindow.window;
    const api = createInvokeApi(win);
    if (api !== null) {
        installBridges(win, api, win[SERVER_ORIGIN_GLOBAL]);
    }
}
