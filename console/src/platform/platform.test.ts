import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { request, requestFlow } from "../api/client";
import { stubLocation } from "../testing/location";
import {
    configurePlatform,
    platform,
    sessionStore,
    type KeyValueStorage,
} from "./index";

const defaults = platform();

function visibilityDescriptor(): PropertyDescriptor | undefined {
    return Object.getOwnPropertyDescriptor(document, "visibilityState");
}

function setVisibility(state: DocumentVisibilityState): void {
    Object.defineProperty(document, "visibilityState", {
        configurable: true,
        get: () => state,
    });
}

function restoreVisibility(original: PropertyDescriptor | undefined): void {
    if (original === undefined) {
        delete (document as unknown as Record<string, unknown>).visibilityState;
        return;
    }
    Object.defineProperty(document, "visibilityState", original);
}

beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
    document.documentElement.lang = "";
});

afterEach(() => {
    configurePlatform(defaults);
    vi.unstubAllGlobals();
});

describe("web defaults", () => {
    it("exposes the empty base URLs and empty apiBase", () => {
        const expectedAuthBase = (import.meta.env.VITE_AUTH_BASE ?? "")
            .trim()
            .replace(/\/+$/, "");
        expect(platform().apiBase).toBe("");
        expect(platform().authBase).toBe(expectedAuthBase);
    });

    it("uses localStorage as storage and sessionStorage as session storage", () => {
        platform().storage.setItem("poph-console.test", "local");
        platform().sessionStorage.setItem("poph-console.test", "session");

        expect(window.localStorage.getItem("poph-console.test")).toBe("local");
        expect(window.sessionStorage.getItem("poph-console.test")).toBe("session");
        expect(platform().storage.getItem("poph-console.test")).toBe("local");
        expect(platform().sessionStorage.getItem("poph-console.test")).toBe("session");

        platform().storage.removeItem("poph-console.test");
        platform().sessionStorage.removeItem("poph-console.test");

        expect(platform().storage.getItem("poph-console.test")).toBeNull();
        expect(platform().sessionStorage.getItem("poph-console.test")).toBeNull();
    });

    it("delegates fetch and streamFetch to the global fetch lazily", async () => {
        const fetcher = vi.fn(async () => new Response("ok"));
        vi.stubGlobal("fetch", fetcher);

        await platform().fetch("/items", { method: "GET" });
        await platform().streamFetch("/events", { method: "POST" });

        expect(fetcher).toHaveBeenCalledTimes(2);
        expect(fetcher).toHaveBeenNthCalledWith(1, "/items", { method: "GET" });
        expect(fetcher).toHaveBeenNthCalledWith(2, "/events", { method: "POST" });
    });

    it("writes and reads the document language", () => {
        platform().documentLanguage.set("pt-BR");
        expect(document.documentElement.lang).toBe("pt-BR");
        expect(platform().documentLanguage.get()).toBe("pt-BR");
    });

    it("performs hard navigation through window.location.assign", () => {
        const location = stubLocation("https://console.example.com/orgs");
        platform().navigateHard("/orgs/org_1/inicio");
        expect(location.assign).toHaveBeenCalledWith("/orgs/org_1/inicio");
    });

    it("creates and revokes web object URLs from image bytes", () => {
        const originalCreate = Object.getOwnPropertyDescriptor(URL, "createObjectURL");
        const originalRevoke = Object.getOwnPropertyDescriptor(URL, "revokeObjectURL");
        const create = vi.fn((_blob: Blob) => "blob:image-1");
        const revoke = vi.fn();
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: create,
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: revoke,
        });
        try {
            const bytes = new Uint8Array([1, 2, 3]);
            expect(platform().imageUrls.create(bytes, "image/jpeg")).toBe("blob:image-1");
            const blob = create.mock.calls[0]?.[0];
            expect(blob).toBeInstanceOf(Blob);
            expect(blob?.type).toBe("image/jpeg");
            expect(blob?.size).toBe(3);
            platform().imageUrls.revoke("blob:image-1");
            expect(revoke).toHaveBeenCalledWith("blob:image-1");

            create.mockImplementation(() => {
                throw new Error("unavailable");
            });
            expect(platform().imageUrls.create(bytes, "image/png")).toBeNull();
        } finally {
            if (originalCreate === undefined) {
                delete (URL as unknown as Record<string, unknown>).createObjectURL;
            } else {
                Object.defineProperty(URL, "createObjectURL", originalCreate);
            }
            if (originalRevoke === undefined) {
                delete (URL as unknown as Record<string, unknown>).revokeObjectURL;
            } else {
                Object.defineProperty(URL, "revokeObjectURL", originalRevoke);
            }
        }
    });

    it("downloads through a temporary anchor", () => {
        const clicks: Array<{ href: string; download: string; rel: string; display: string }> = [];
        vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function capture(
            this: HTMLAnchorElement,
        ) {
                clicks.push({
                    href: this.href,
                    download: this.download,
                    rel: this.rel,
                    display: this.style.display,
                });
            });
        const countBefore = document.body.querySelectorAll("a").length;

        platform().download("blob:ready-1", "exam.pdf");

        expect(clicks).toEqual([
            {
                href: "blob:ready-1",
                download: "exam.pdf",
                rel: "noopener",
                display: "none",
            },
        ]);
        expect(document.body.querySelectorAll("a")).toHaveLength(countBefore);
    });
});

describe("app focus", () => {
    it("reports visibility from document.visibilityState", () => {
        const original = visibilityDescriptor();
        try {
            setVisibility("hidden");
            expect(platform().appFocus.isVisible()).toBe(false);
            setVisibility("visible");
            expect(platform().appFocus.isVisible()).toBe(true);
        } finally {
            restoreVisibility(original);
        }
    });

    it("notifies on focus and on visibilitychange only when visible", () => {
        const original = visibilityDescriptor();
        const listener = vi.fn();
        try {
            setVisibility("hidden");
            const unsubscribe = platform().appFocus.subscribe(listener);

            document.dispatchEvent(new Event("visibilitychange"));
            expect(listener).not.toHaveBeenCalled();

            window.dispatchEvent(new Event("focus"));
            expect(listener).toHaveBeenCalledTimes(1);

            setVisibility("visible");
            document.dispatchEvent(new Event("visibilitychange"));
            expect(listener).toHaveBeenCalledTimes(2);

            unsubscribe();
            window.dispatchEvent(new Event("focus"));
            document.dispatchEvent(new Event("visibilitychange"));
            expect(listener).toHaveBeenCalledTimes(2);
        } finally {
            restoreVisibility(original);
        }
    });
});

describe("configurePlatform", () => {
    it("overrides only the supplied adapters", async () => {
        const values = new Map<string, string>();
        const customStorage: KeyValueStorage = {
            getItem: (key) => values.get(key) ?? null,
            setItem: (key, value) => {
                values.set(key, value);
            },
            removeItem: (key) => {
                values.delete(key);
            },
        };
        const customSession: KeyValueStorage = {
            getItem: () => "session-value",
            setItem: () => {},
            removeItem: () => {},
        };
        const customFetch = vi.fn(async () => new Response(JSON.stringify({ ok: true })));
        const customStreamFetch = vi.fn(async () => new Response("stream"));

        configurePlatform({
            storage: customStorage,
            sessionStorage: customSession,
            fetch: customFetch,
            streamFetch: customStreamFetch,
            apiBase: "/admin",
            authBase: "https://auth.example.com",
        });

        const current = platform();
        expect(current.storage).toBe(customStorage);
        expect(current.sessionStorage).toBe(customSession);
        expect(sessionStore()).toBe(customSession);
        expect(current.fetch).toBe(customFetch);
        expect(current.streamFetch).toBe(customStreamFetch);
        expect(current.apiBase).toBe("/admin");
        expect(current.authBase).toBe("https://auth.example.com");
        expect(current.appFocus).toBe(defaults.appFocus);
        expect(current.documentLanguage).toBe(defaults.documentLanguage);
        expect(current.navigateHard).toBe(defaults.navigateHard);
        expect(current.download).toBe(defaults.download);
        expect(current.imageUrls).toBe(defaults.imageUrls);

        await request("/orgs");
        await requestFlow("/stream");

        expect(customFetch).toHaveBeenCalledWith("/admin/orgs", {
            headers: expect.any(Headers),
        });
        expect(customStreamFetch).toHaveBeenCalledWith("/admin/stream", {
            headers: expect.any(Headers),
        });
    });

    it("restores the captured web defaults", () => {
        configurePlatform({ apiBase: "/admin" });
        expect(platform().apiBase).toBe("/admin");
        configurePlatform(defaults);
        expect(platform().apiBase).toBe("");
        expect(platform().fetch).toBe(defaults.fetch);
    });
});
