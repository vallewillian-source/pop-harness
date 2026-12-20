export const LOCAL_SIGN_OUT_KEY = "poph-console.explicitSignOut";

const SIGNED_OUT_VALUE = "1";

export type LocalSessionStorage = {
    getItem(key: string): string | null;
    setItem(key: string, value: string): void;
    removeItem(key: string): void;
};

export type LocalSessionScope = {
    consoleHost?: unknown;
};

export type LocalSessionCapableHost = {
    readonly version: number;
    localSession(): Promise<{ token: string } | null>;
};

function resolveStorage(storage?: LocalSessionStorage): LocalSessionStorage | null {
    if (storage !== undefined) {
        return storage;
    }
    try {
        return window.sessionStorage;
    } catch {
        return null;
    }
}

export function markExplicitSignOut(storage?: LocalSessionStorage): void {
    const target = resolveStorage(storage);
    if (target === null) {
        return;
    }
    try {
        target.setItem(LOCAL_SIGN_OUT_KEY, SIGNED_OUT_VALUE);
    } catch {
        return;
    }
}

export function clearExplicitSignOut(storage?: LocalSessionStorage): void {
    const target = resolveStorage(storage);
    if (target === null) {
        return;
    }
    try {
        target.removeItem(LOCAL_SIGN_OUT_KEY);
    } catch {
        return;
    }
}

export function hasExplicitSignOut(storage?: LocalSessionStorage): boolean {
    const target = resolveStorage(storage);
    if (target === null) {
        return false;
    }
    try {
        return target.getItem(LOCAL_SIGN_OUT_KEY) === SIGNED_OUT_VALUE;
    } catch {
        return false;
    }
}

export function readLocalSessionHost(
    scope: LocalSessionScope = globalThis,
): LocalSessionCapableHost | null {
    const candidate = scope.consoleHost;
    if (candidate === null || typeof candidate !== "object") {
        return null;
    }
    const host = candidate as { version?: unknown; localSession?: unknown };
    if (typeof host.version !== "number" || host.version < 2) {
        return null;
    }
    if (typeof host.localSession !== "function") {
        return null;
    }
    return host as unknown as LocalSessionCapableHost;
}

export async function requestLocalSessionToken(
    scope: LocalSessionScope = globalThis,
    storage?: LocalSessionStorage,
): Promise<string | null> {
    const target = resolveStorage(storage);
    if (target === null || hasExplicitSignOut(target)) {
        return null;
    }
    const host = readLocalSessionHost(scope);
    if (host === null) {
        return null;
    }
    try {
        const result = await host.localSession();
        if (result === null || typeof result !== "object") {
            return null;
        }
        const token = (result as { token?: unknown }).token;
        if (typeof token !== "string") {
            return null;
        }
        const clean = token.trim();
        return clean === "" ? null : clean;
    } catch {
        return null;
    }
}
