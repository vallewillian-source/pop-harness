import type {
    ConsoleHostBridge,
    ConsoleHostNotification,
} from "../../../desktop/src/shared/bridge.js";
import type { InvokeApi } from "./invoke.js";

export const CONSOLE_HOST_ACTIVATE_EVENT = "console-host-activate";

function activationPath(payload: unknown): string | null {
    if (typeof payload === "string") {
        return payload;
    }
    if (payload !== null && typeof payload === "object" && "path" in payload) {
        const path = (payload as { path: unknown }).path;
        if (typeof path === "string") {
            return path;
        }
    }
    return null;
}

export function createConsoleHostBridge(api: InvokeApi): ConsoleHostBridge {
    return Object.freeze({
        version: 2,
        isSupported: () =>
            api.invoke("console_host_is_supported", {}) as ReturnType<ConsoleHostBridge["isSupported"]>,
        notify: (input: ConsoleHostNotification) =>
            api.invoke("console_host_notify", { input }) as ReturnType<ConsoleHostBridge["notify"]>,
        localSession: () =>
            api.invoke("console_host_local_session", {}) as ReturnType<
                ConsoleHostBridge["localSession"]
            >,
        onActivate: (callback: (path: string) => void): (() => void) => {
            if (typeof callback !== "function") {
                throw new TypeError("onActivate requires a function");
            }
            let active = true;
            let unlisten: (() => void) | null = null;
            const pending = api.listen(CONSOLE_HOST_ACTIVATE_EVENT, (event) => {
                if (!active) {
                    return;
                }
                const path = activationPath(event.payload);
                if (path !== null) {
                    callback(path);
                }
            });
            pending.then(
                (release) => {
                    unlisten = release;
                    if (!active) {
                        release();
                    }
                },
                () => undefined,
            );
            return () => {
                if (!active) {
                    return;
                }
                active = false;
                if (unlisten !== null) {
                    unlisten();
                }
            };
        },
    });
}
