"use strict";
(() => {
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

  var TAURI_APP_ORIGIN = "tauri://localhost";
  var WINDOWS_APP_ORIGIN = "http://tauri.localhost";
  var SERVER_ORIGIN_GLOBAL = "__POPH_SERVER_ORIGIN__";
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
  function isAppOrigin(origin) {
    return origin === TAURI_APP_ORIGIN || origin === WINDOWS_APP_ORIGIN;
  }
  function installBridges(win, api, serverOrigin) {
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
  function renderBridgeInitScript(serverOrigin, bundleSource) {
    const prefix = `window.${SERVER_ORIGIN_GLOBAL}=${JSON.stringify(serverOrigin)};`;
    return `${prefix}
${bundleSource}`;
  }
  var globalWindow = globalThis;
  if (globalWindow.window !== void 0) {
    const win = globalWindow.window;
    const api = createInvokeApi(win);
    if (api !== null) {
      installBridges(win, api, win[SERVER_ORIGIN_GLOBAL]);
    }
  }
})();
