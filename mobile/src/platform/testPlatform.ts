import type { KeyValueStorage, Platform } from "@console/platform";

function mapStorage(): KeyValueStorage {
    const values = new Map<string, string>();
    return {
        getItem: (key) => values.get(key) ?? null,
        setItem: (key, value) => {
            values.set(key, value);
        },
        removeItem: (key) => {
            values.delete(key);
        },
    };
}

export function createMockPlatformModule() {
    let language = "";
    let active: Platform = {
        storage: mapStorage(),
        sessionStorage: mapStorage(),
        appFocus: {
            subscribe: () => () => undefined,
            isVisible: () => true,
        },
        documentLanguage: {
            get: () => language,
            set: (value) => {
                language = value;
            },
        },
        navigateHard: () => undefined,
        download: () => undefined,
        fetch: (input, init) => globalThis.fetch(input, init),
        streamFetch: (input, init) => globalThis.fetch(input, init),
        apiBase: "",
        authBase: "",
    };
    return {
        configurePlatform: (overrides: Partial<Platform> = {}) => {
            active = { ...active, ...overrides };
        },
        platform: () => active,
        sessionStore: () => active.sessionStorage,
    };
}
