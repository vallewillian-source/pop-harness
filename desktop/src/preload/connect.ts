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
};

electron.contextBridge.exposeInMainWorld("desktop", desktopBridge);
