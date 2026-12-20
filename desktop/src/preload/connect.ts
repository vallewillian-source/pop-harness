type ElectronBridgeModule = {
    contextBridge: {
        exposeInMainWorld(key: string, api: Record<string, unknown>): void;
    };
    ipcRenderer: {
        invoke(channel: string, ...args: unknown[]): Promise<unknown>;
    };
};

const electron = require("electron") as ElectronBridgeModule;

const desktopBridge = {
    getServer: () => electron.ipcRenderer.invoke("desktop:get-server"),
    testServer: (input: string) => electron.ipcRenderer.invoke("desktop:test-server", input),
    saveServer: (origin: string) => electron.ipcRenderer.invoke("desktop:save-server", origin),
    cancel: async (action?: "back" | "change_server") => {
        await electron.ipcRenderer.invoke("desktop:cancel", action);
    },
    retry: () => electron.ipcRenderer.invoke("desktop:retry"),
    locale: () => electron.ipcRenderer.invoke("desktop:locale"),
    localState: () => electron.ipcRenderer.invoke("desktop:local-state"),
    localCheck: () => electron.ipcRenderer.invoke("local-check"),
    localRunStep: (step: string) => electron.ipcRenderer.invoke("local-run-step", step),
    localCancel: async () => {
        await electron.ipcRenderer.invoke("local-cancel");
    },
    localSettingsGet: () => electron.ipcRenderer.invoke("local-settings-get"),
    localSettingsSet: (update: unknown) => electron.ipcRenderer.invoke("local-settings-set", update),
    localStart: () => electron.ipcRenderer.invoke("local-start"),
    localStop: () => electron.ipcRenderer.invoke("local-stop"),
    localRestart: () => electron.ipcRenderer.invoke("local-restart"),
    localRevealToken: () => electron.ipcRenderer.invoke("local-reveal-token"),
    localOpenFolder: (kind: "data" | "logs") => electron.ipcRenderer.invoke("local-open-folder", kind),
    choose: async (choice: "local" | "remote") => {
        await electron.ipcRenderer.invoke("choose", choice);
    },
    localTestLlm: (input: unknown) => electron.ipcRenderer.invoke("desktop:local-test-llm", input),
    backToChoice: async () => {
        await electron.ipcRenderer.invoke("desktop:back-to-choice");
    },
};

electron.contextBridge.exposeInMainWorld("desktop", desktopBridge);
