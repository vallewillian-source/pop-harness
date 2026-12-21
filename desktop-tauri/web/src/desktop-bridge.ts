import type { DesktopBridge } from "../../../desktop/src/shared/bridge.js";
import type { InvokeApi } from "./invoke.js";

export function createDesktopBridge(api: InvokeApi): DesktopBridge {
    return {
        getServer: () => api.invoke("desktop_get_server", {}) as ReturnType<DesktopBridge["getServer"]>,
        testServer: (input) =>
            api.invoke("desktop_test_server", { input }) as ReturnType<DesktopBridge["testServer"]>,
        saveServer: (origin) =>
            api.invoke("desktop_save_server", { origin }) as ReturnType<DesktopBridge["saveServer"]>,
        cancel: async (action) => {
            await api.invoke("desktop_cancel", action === undefined ? {} : { action });
        },
        retry: () => api.invoke("desktop_retry", {}) as ReturnType<DesktopBridge["retry"]>,
        locale: () => api.invoke("desktop_locale", {}) as ReturnType<DesktopBridge["locale"]>,
        localState: () =>
            api.invoke("desktop_local_state", {}) as ReturnType<DesktopBridge["localState"]>,
        localCheck: () =>
            api.invoke("desktop_local_check", {}) as ReturnType<DesktopBridge["localCheck"]>,
        localRunStep: (step) =>
            api.invoke("desktop_local_run_step", { step }) as ReturnType<DesktopBridge["localRunStep"]>,
        localCancel: async () => {
            await api.invoke("desktop_local_cancel", {});
        },
        localSettingsGet: () =>
            api.invoke("desktop_local_settings_get", {}) as ReturnType<DesktopBridge["localSettingsGet"]>,
        localSettingsSet: (update) =>
            api.invoke("desktop_local_settings_set", { update }) as ReturnType<
                DesktopBridge["localSettingsSet"]
            >,
        localStart: () =>
            api.invoke("desktop_local_start", {}) as ReturnType<DesktopBridge["localStart"]>,
        localStop: () => api.invoke("desktop_local_stop", {}) as ReturnType<DesktopBridge["localStop"]>,
        localRestart: () =>
            api.invoke("desktop_local_restart", {}) as ReturnType<DesktopBridge["localRestart"]>,
        localRevealToken: () =>
            api.invoke("desktop_local_reveal_token", {}) as ReturnType<DesktopBridge["localRevealToken"]>,
        localOpenFolder: (kind) =>
            api.invoke("desktop_local_open_folder", { kind }) as ReturnType<
                DesktopBridge["localOpenFolder"]
            >,
        choose: async (choice) => {
            await api.invoke("desktop_choose", { choice });
        },
        localTestLlm: (input) =>
            api.invoke("desktop_local_test_llm", { input }) as ReturnType<DesktopBridge["localTestLlm"]>,
        backToChoice: async () => {
            await api.invoke("desktop_back_to_choice", {});
        },
    };
}
