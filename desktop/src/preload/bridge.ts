import {
    IPC_CHANNELS,
    type CancelAction,
    type DesktopBridge,
    type Locale,
    type ProbeResult,
    type RetryResult,
    type SaveServerResult,
    type ServerState,
} from "../shared/bridge.js";

export type InvokeFn = (channel: string, ...args: unknown[]) => Promise<unknown>;

export function createDesktopBridge(invoke: InvokeFn): DesktopBridge {
    return {
        getServer: async () => (await invoke(IPC_CHANNELS.getServer)) as ServerState,
        testServer: async (input: string) => (await invoke(IPC_CHANNELS.testServer, input)) as ProbeResult,
        saveServer: async (origin: string) => (await invoke(IPC_CHANNELS.saveServer, origin)) as SaveServerResult,
        cancel: async (action?: CancelAction) => {
            await invoke(IPC_CHANNELS.cancel, action);
        },
        retry: async () => (await invoke(IPC_CHANNELS.retry)) as RetryResult,
        locale: async () => (await invoke(IPC_CHANNELS.locale)) as Locale,
    };
}
