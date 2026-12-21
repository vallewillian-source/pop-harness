export type TauriEvent = {
    payload: unknown;
};

export type TauriListenHandler = (event: TauriEvent) => void;

export type TauriUnlisten = () => void;

export type TauriInternals = {
    invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    listen: (event: string, handler: TauriListenHandler) => Promise<TauriUnlisten>;
};

export type InvokeApi = {
    invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    listen: (event: string, handler: TauriListenHandler) => Promise<TauriUnlisten>;
};

export type TauriWindow = {
    __TAURI_INTERNALS__?: TauriInternals;
};

export function createInvokeApi(win: TauriWindow): InvokeApi | null {
    const internals = win.__TAURI_INTERNALS__;
    if (internals === undefined) {
        return null;
    }
    return {
        invoke: (cmd, args) =>
            args === undefined ? internals.invoke(cmd) : internals.invoke(cmd, args),
        listen: (event, handler) => internals.listen(event, handler),
    };
}

export function requireInvokeApi(win: TauriWindow): InvokeApi {
    const api = createInvokeApi(win);
    if (api === null) {
        throw new Error("Tauri internals are not available on this window");
    }
    return api;
}
