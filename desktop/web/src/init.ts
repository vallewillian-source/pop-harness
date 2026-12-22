import type { ConsoleHostBridge, DesktopBridge } from "../../src/shared/bridge.js";
import localOrigins from "../../local-origins.json";
import { createConsoleHostBridge } from "./console-host-bridge.js";
import { createDesktopBridge } from "./desktop-bridge.js";
import type { InvokeApi, TauriWindow } from "./invoke.js";
import { createInvokeApi, windowOrigin } from "./invoke.js";

export const TAURI_APP_ORIGIN = localOrigins.tauri;
export const WINDOWS_APP_ORIGIN = localOrigins.windows;

export const APP_ORIGIN_GLOBAL = "__POPH_APP_ORIGIN__";
export const SERVER_ORIGIN_GLOBAL = "__POPH_SERVER_ORIGIN__";
export const REPORT_PAGE_READY_GLOBAL = "__POPH_REPORT_PAGE_READY__";
export const PAGE_READY_COMMAND = "console_host_page_ready";

export type BridgeWindow = TauriWindow & {
    location: { origin: string };
    desktop?: DesktopBridge;
    consoleHost?: ConsoleHostBridge;
    "__POPH_APP_ORIGIN__"?: unknown;
    "__POPH_SERVER_ORIGIN__"?: unknown;
    "__POPH_REPORT_PAGE_READY__"?: unknown;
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

export function isAppOrigin(origin: string, expected?: unknown): boolean {
    if (origin !== TAURI_APP_ORIGIN && origin !== WINDOWS_APP_ORIGIN) {
        return false;
    }
    if (expected === undefined) {
        return true;
    }
    return typeof expected === "string" && origin === expected;
}

export function installBridges(
    win: BridgeWindow,
    api: InvokeApi,
    serverOrigin: unknown,
    appOrigin?: unknown,
    reportPageReady?: unknown,
): BridgeInstall {
    const origin = windowOrigin(win);
    if (origin !== null && isAppOrigin(origin, appOrigin)) {
        win.desktop = createDesktopBridge(api);
        return { desktop: true, consoleHost: false };
    }
    const configured = normalizeServerOrigin(serverOrigin);
    if (origin !== null && configured !== null && origin === configured) {
        win.consoleHost = createConsoleHostBridge(api);
        if (reportPageReady === true) {
            void Promise.resolve(api.invoke(PAGE_READY_COMMAND, {})).catch(() => undefined);
        }
        return { desktop: false, consoleHost: true };
    }
    return { desktop: false, consoleHost: false };
}

export function renderBridgeInitScript(
    appOrigin: string,
    serverOrigin: string | null,
    reportPageReady: boolean,
    bundleSource: string,
): string {
    const prefix = [
        `window.${APP_ORIGIN_GLOBAL}=${JSON.stringify(appOrigin)};`,
        `window.${SERVER_ORIGIN_GLOBAL}=${JSON.stringify(serverOrigin)};`,
        `window.${REPORT_PAGE_READY_GLOBAL}=${reportPageReady ? "true" : "false"};`,
    ].join("\n");
    return `${prefix}\n${bundleSource}`;
}

const globalWindow = globalThis as { window?: BridgeWindow };

if (globalWindow.window !== undefined) {
    const win = globalWindow.window;
    const api = createInvokeApi(win);
    if (api !== null) {
        installBridges(
            win,
            api,
            win[SERVER_ORIGIN_GLOBAL],
            win[APP_ORIGIN_GLOBAL],
            win[REPORT_PAGE_READY_GLOBAL],
        );
    }
}
