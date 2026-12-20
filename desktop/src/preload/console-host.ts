type ConsoleHostElectronModule = {
    contextBridge: {
        exposeInMainWorld(key: string, api: Record<string, unknown>): void;
    };
    ipcRenderer: {
        invoke(channel: string, ...args: unknown[]): Promise<unknown>;
        on(channel: string, listener: (event: unknown, ...args: unknown[]) => void): void;
        removeListener(channel: string, listener: (event: unknown, ...args: unknown[]) => void): void;
    };
};

const consoleHostElectron = require("electron") as ConsoleHostElectronModule;

const consoleHostBridge = Object.freeze({
    version: 2,
    isSupported: (): Promise<boolean> =>
        consoleHostElectron.ipcRenderer.invoke("console-host:is-supported") as Promise<boolean>,
    notify: (input: unknown): Promise<boolean> =>
        consoleHostElectron.ipcRenderer.invoke("console-host:notify", input) as Promise<boolean>,
    localSession: (): Promise<{ token: string } | null> =>
        consoleHostElectron.ipcRenderer.invoke("console-host:local-session") as Promise<{
            token: string;
        } | null>,
    onActivate: (callback: (path: string) => void): (() => void) => {
        if (typeof callback !== "function") {
            throw new TypeError("onActivate requires a function");
        }
        const listener = (_event: unknown, path: unknown): void => {
            if (typeof path === "string") {
                callback(path);
            }
        };
        consoleHostElectron.ipcRenderer.on("console-host:activate", listener);
        return () => {
            consoleHostElectron.ipcRenderer.removeListener("console-host:activate", listener);
        };
    },
});

consoleHostElectron.contextBridge.exposeInMainWorld("consoleHost", consoleHostBridge);
