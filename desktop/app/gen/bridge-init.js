"use strict";
(() => {
  var local_origins_default = {
    tauri: "tauri://localhost",
    windows: "http://tauri.localhost"
  };

  var CONSOLE_HOST_ACTIVATE_EVENT = "console-host-activate";
  function activationPath(payload) {
    if (typeof payload === "string") {
      return payload;
    }
    if (payload !== null && typeof payload === "object" && "path" in payload) {
      const path = payload.path;
      if (typeof path === "string") {
        return path;
      }
    }
    return null;
  }
  function createConsoleHostBridge(api) {
    return Object.freeze({
      version: 2,
      isSupported: () => api.invoke("console_host_is_supported", {}),
      notify: (input) => api.invoke("console_host_notify", { input }),
      localSession: () => api.invoke("console_host_local_session", {}),
      onActivate: (callback) => {
        if (typeof callback !== "function") {
          throw new TypeError("onActivate requires a function");
        }
        let active = true;
        let unlisten = null;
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
          () => void 0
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
      }
    });
  }

  function createDesktopBridge(api) {
    return {
      getServer: () => api.invoke("desktop_get_server", {}),
      testServer: (input) => api.invoke("desktop_test_server", { input }),
      saveServer: (origin) => api.invoke("desktop_save_server", { origin }),
      cancel: async (action) => {
        await api.invoke("desktop_cancel", action === void 0 ? {} : { action });
      },
      retry: () => api.invoke("desktop_retry", {}),
      locale: () => api.invoke("desktop_locale", {}),
      localState: () => api.invoke("desktop_local_state", {}),
      localCheck: () => api.invoke("desktop_local_check", {}),
      localRunStep: (step) => api.invoke("desktop_local_run_step", { step }),
      localCancel: async () => {
        await api.invoke("desktop_local_cancel", {});
      },
      localSettingsGet: () => api.invoke("desktop_local_settings_get", {}),
      localSettingsSet: (update) => api.invoke("desktop_local_settings_set", { update }),
      localStart: () => api.invoke("desktop_local_start", {}),
      localStop: () => api.invoke("desktop_local_stop", {}),
      localRestart: () => api.invoke("desktop_local_restart", {}),
      localRevealToken: () => api.invoke("desktop_local_reveal_token", {}),
      localOpenFolder: (kind) => api.invoke("desktop_local_open_folder", { kind }),
      choose: async (choice) => {
        await api.invoke("desktop_choose", { choice });
      },
      localTestLlm: (input) => api.invoke("desktop_local_test_llm", { input }),
      backToChoice: async () => {
        await api.invoke("desktop_back_to_choice", {});
      }
    };
  }

  function windowOrigin(win) {
    const origin = win.location?.origin;
    return typeof origin === "string" && origin.length > 0 ? origin : null;
  }
  function createInvokeApi(win) {
    const internals = win.__TAURI_INTERNALS__;
    if (internals === void 0) {
      return null;
    }
    return {
      invoke: (cmd, args) => args === void 0 ? internals.invoke(cmd) : internals.invoke(cmd, args),
      listen: async (event, handler) => {
        const label = internals.metadata?.currentWebview?.label;
        if (typeof label !== "string" || label.length === 0) {
          throw new Error("Tauri webview metadata are not available");
        }
        const handlerId = internals.transformCallback((rawEvent) => {
          const payload = rawEvent !== null && typeof rawEvent === "object" && "payload" in rawEvent ? rawEvent.payload : void 0;
          handler({ payload });
        });
        let rawEventId;
        try {
          rawEventId = await internals.invoke("plugin:event|listen", {
            event,
            target: { kind: "Webview", label },
            handler: handlerId
          });
        } catch (error) {
          if (typeof internals.unregisterCallback === "function") {
            internals.unregisterCallback(handlerId);
          }
          throw error;
        }
        const eventId = typeof rawEventId === "number" ? rawEventId : Number(rawEventId);
        let released = false;
        return () => {
          if (released) {
            return;
          }
          released = true;
          const eventInternals = win.__TAURI_EVENT_PLUGIN_INTERNALS__;
          if (typeof eventInternals?.unregisterListener === "function") {
            eventInternals.unregisterListener(event, eventId);
          }
          if (typeof internals.unregisterCallback === "function") {
            internals.unregisterCallback(handlerId);
          }
          void Promise.resolve(
            internals.invoke("plugin:event|unlisten", { event, eventId })
          ).catch(() => void 0);
        };
      }
    };
  }

  var TAURI_APP_ORIGIN = local_origins_default.tauri;
  var WINDOWS_APP_ORIGIN = local_origins_default.windows;
  var APP_ORIGIN_GLOBAL = "__POPH_APP_ORIGIN__";
  var SERVER_ORIGIN_GLOBAL = "__POPH_SERVER_ORIGIN__";
  var REPORT_PAGE_READY_GLOBAL = "__POPH_REPORT_PAGE_READY__";
  var PAGE_READY_COMMAND = "console_host_page_ready";
  function normalizeServerOrigin(value) {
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
  function isAppOrigin(origin, expected) {
    if (origin !== TAURI_APP_ORIGIN && origin !== WINDOWS_APP_ORIGIN) {
      return false;
    }
    if (expected === void 0) {
      return true;
    }
    return typeof expected === "string" && origin === expected;
  }
  function installBridges(win, api, serverOrigin, appOrigin, reportPageReady) {
    const origin = windowOrigin(win);
    if (origin !== null && isAppOrigin(origin, appOrigin)) {
      win.desktop = createDesktopBridge(api);
      return { desktop: true, consoleHost: false };
    }
    const configured = normalizeServerOrigin(serverOrigin);
    if (origin !== null && configured !== null && origin === configured) {
      win.consoleHost = createConsoleHostBridge(api);
      if (reportPageReady === true) {
        void Promise.resolve(api.invoke(PAGE_READY_COMMAND, {})).catch(() => void 0);
      }
      return { desktop: false, consoleHost: true };
    }
    return { desktop: false, consoleHost: false };
  }
  function renderBridgeInitScript(appOrigin, serverOrigin, reportPageReady, bundleSource) {
    const prefix = [
      `window.${APP_ORIGIN_GLOBAL}=${JSON.stringify(appOrigin)};`,
      `window.${SERVER_ORIGIN_GLOBAL}=${JSON.stringify(serverOrigin)};`,
      `window.${REPORT_PAGE_READY_GLOBAL}=${reportPageReady ? "true" : "false"};`
    ].join("\n");
    return `${prefix}
${bundleSource}`;
  }
  var globalWindow = globalThis;
  if (globalWindow.window !== void 0) {
    const win = globalWindow.window;
    const api = createInvokeApi(win);
    if (api !== null) {
      installBridges(
        win,
        api,
        win[SERVER_ORIGIN_GLOBAL],
        win[APP_ORIGIN_GLOBAL],
        win[REPORT_PAGE_READY_GLOBAL]
      );
    }
  }
})();
