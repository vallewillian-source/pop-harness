export type TauriEvent = {
    payload: unknown;
};

export type TauriListenHandler = (event: TauriEvent) => void;

export type TauriUnlisten = () => void;

export type TauriInternals = {
    invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    transformCallback: (callback: (event: unknown) => void, once?: boolean) => number;
    unregisterCallback?: (id: number) => void;
    metadata?: {
        currentWebview?: {
            label?: string;
        };
    };
};

type TauriEventPluginInternals = {
    unregisterListener?: (event: string, eventId: number) => void;
};

type TauriWindowWithEventInternals = TauriWindow & {
    __TAURI_EVENT_PLUGIN_INTERNALS__?: TauriEventPluginInternals;
};

export type InvokeApi = {
    invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    listen: (event: string, handler: TauriListenHandler) => Promise<TauriUnlisten>;
};

export type TauriWindow = {
    __TAURI_INTERNALS__?: TauriInternals;
};

export type OriginWindow = {
    location?: { origin?: unknown };
};

export function windowOrigin(win: OriginWindow): string | null {
    const origin = win.location?.origin;
    return typeof origin === "string" && origin.length > 0 ? origin : null;
}

export function createInvokeApi(win: TauriWindow): InvokeApi | null {
    const internals = win.__TAURI_INTERNALS__;
    if (internals === undefined) {
        return null;
    }
    return {
        invoke: (cmd, args) =>
            args === undefined ? internals.invoke(cmd) : internals.invoke(cmd, args),
        listen: async (event, handler) => {
            const label = internals.metadata?.currentWebview?.label;
            if (typeof label !== "string" || label.length === 0) {
                throw new Error("Tauri webview metadata are not available");
            }
            const handlerId = internals.transformCallback((rawEvent) => {
                const payload =
                    rawEvent !== null && typeof rawEvent === "object" && "payload" in rawEvent
                        ? (rawEvent as { payload: unknown }).payload
                        : undefined;
                handler({ payload });
            });
            let rawEventId: unknown;
            try {
                rawEventId = await internals.invoke("plugin:event|listen", {
                    event,
                    target: { kind: "Webview", label },
                    handler: handlerId,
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
                const eventInternals = (win as TauriWindowWithEventInternals)
                    .__TAURI_EVENT_PLUGIN_INTERNALS__;
                if (typeof eventInternals?.unregisterListener === "function") {
                    eventInternals.unregisterListener(event, eventId);
                }
                if (typeof internals.unregisterCallback === "function") {
                    internals.unregisterCallback(handlerId);
                }
                void Promise.resolve(
                    internals.invoke("plugin:event|unlisten", { event, eventId }),
                ).catch(() => undefined);
            };
        },
    };
}

export function requireInvokeApi(win: TauriWindow): InvokeApi {
    const api = createInvokeApi(win);
    if (api === null) {
        throw new Error("Tauri internals are not available on this window");
    }
    return api;
}
