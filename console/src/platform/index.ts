export type KeyValueStorage = {
    getItem(key: string): string | null;
    setItem(key: string, value: string): void;
    removeItem(key: string): void;
};

export type AppFocus = {
    subscribe(listener: () => void): () => void;
    isVisible(): boolean;
};

export type DocumentLanguage = {
    get(): string;
    set(language: string): void;
};

export type PlatformFetch = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

export type ImageUrlFactory = {
    create(bytes: Uint8Array, mimeType: string): string | null;
    revoke(url: string): void;
};

export type Platform = {
    storage: KeyValueStorage;
    sessionStorage: KeyValueStorage;
    appFocus: AppFocus;
    documentLanguage: DocumentLanguage;
    navigateHard: (url: string) => void;
    download: (url: string, name: string) => void;
    fetch: PlatformFetch;
    streamFetch: PlatformFetch;
    imageUrls: ImageUrlFactory;
    apiBase: string;
    authBase: string;
};

export type PlatformOverrides = Partial<Platform>;

function runtimeStorage(read: () => Storage | undefined): KeyValueStorage {
    return {
        getItem(key) {
            return read()?.getItem(key) ?? null;
        },
        setItem(key, value) {
            read()?.setItem(key, value);
        },
        removeItem(key) {
            read()?.removeItem(key);
        },
    };
}

function defaultAuthBase(): string {
    return (import.meta.env?.VITE_AUTH_BASE ?? "").trim().replace(/\/+$/, "");
}

function webImageUrls(): ImageUrlFactory {
    return {
        create(bytes, mimeType) {
            try {
                return URL.createObjectURL(new Blob([bytes as unknown as BlobPart], { type: mimeType }));
            } catch {
                return null;
            }
        },
        revoke(url) {
            try {
                URL.revokeObjectURL(url);
            } catch {
                return;
            }
        },
    };
}

function webPlatform(): Platform {
    return {
        storage: runtimeStorage(() => globalThis.localStorage),
        sessionStorage: runtimeStorage(() => globalThis.sessionStorage),
        appFocus: {
            subscribe(listener) {
                if (typeof window === "undefined" || typeof document === "undefined") {
                    return () => {};
                }
                const onFocus = () => listener();
                const onVisibility = () => {
                    if (document.visibilityState === "visible") listener();
                };
                window.addEventListener("focus", onFocus);
                document.addEventListener("visibilitychange", onVisibility);
                return () => {
                    window.removeEventListener("focus", onFocus);
                    document.removeEventListener("visibilitychange", onVisibility);
                };
            },
            isVisible() {
                return typeof document !== "undefined" && document.visibilityState === "visible";
            },
        },
        documentLanguage: {
            get() {
                return typeof document === "undefined" ? "" : document.documentElement.lang;
            },
            set(language) {
                if (typeof document === "undefined") return;
                document.documentElement.lang = language;
            },
        },
        navigateHard(url) {
            window.location.assign(url);
        },
        download(url, name) {
            const anchor = document.createElement("a");
            anchor.href = url;
            anchor.download = name;
            anchor.rel = "noopener";
            anchor.style.display = "none";
            document.body.appendChild(anchor);
            try {
                anchor.click();
            } finally {
                anchor.remove();
            }
        },
        fetch(input, init) {
            return globalThis.fetch(input, init);
        },
        streamFetch(input, init) {
            return globalThis.fetch(input, init);
        },
        imageUrls: webImageUrls(),
        apiBase: "",
        authBase: defaultAuthBase(),
    };
}

let active: Platform = webPlatform();

export function configurePlatform(overrides: PlatformOverrides = {}): void {
    active = { ...active, ...overrides };
}

export function platform(): Platform {
    return active;
}

export function sessionStore(): KeyValueStorage {
    return platform().sessionStorage;
}
