jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import { catalogs, flatCatalogs } from "./catalog";
import { resolveLocale, isLocale } from "./index";

describe("locale resolution", () => {
    it("prefers the stored choice over the ui-config default", () => {
        expect(resolveLocale("en-US", "pt-BR")).toBe("en-US");
        expect(resolveLocale("pt-BR", "en-US")).toBe("pt-BR");
    });

    it("uses the ui-config default when nothing is stored", () => {
        expect(resolveLocale(null, "pt-BR")).toBe("pt-BR");
        expect(resolveLocale(undefined, "en-US")).toBe("en-US");
        expect(resolveLocale("", "en-US")).toBe("en-US");
    });

    it("falls back to pt-BR when neither source is valid", () => {
        expect(resolveLocale(null, "")).toBe("pt-BR");
        expect(resolveLocale(null, undefined)).toBe("pt-BR");
        expect(resolveLocale("es-ES", "fr-FR")).toBe("pt-BR");
        expect(resolveLocale(42, null)).toBe("pt-BR");
    });

    it("only accepts the supported locales", () => {
        expect(isLocale("pt-BR")).toBe(true);
        expect(isLocale("en-US")).toBe(true);
        expect(isLocale("pt")).toBe(false);
        expect(isLocale(null)).toBe(false);
    });
});

describe("catalog parity", () => {
    it("keeps the same domains and keys in both locales", () => {
        const pt = catalogs["pt-BR"] as Record<string, Record<string, string>>;
        const en = catalogs["en-US"] as Record<string, Record<string, string>>;
        expect(Object.keys(en).sort()).toEqual(Object.keys(pt).sort());
        for (const domain of Object.keys(pt)) {
            expect(Object.keys(en[domain] ?? {}).sort()).toEqual(Object.keys(pt[domain]).sort());
        }
    });

    it("keeps the internal composer hint short and independent of the contact name", () => {
        for (const locale of ["en-US", "pt-BR"] as const) {
            const value = flatCatalogs[locale]["internal.composerPlaceholder"];
            expect(value).toBeTruthy();
            expect(value).not.toContain("{name}");
            expect(value.length).toBeLessThanOrEqual(20);
        }
    });

    it("carries the connection and conversation texts in both locales", () => {
        const expectedEn: Record<string, string> = {
            "shell.connecting": "Connecting…",
            "shell.reconnecting": "Reconnecting…",
            "shell.tryNow": "Try now",
            "shell.noConnection": "No connection",
            "shell.reconnect": "Reconnect",
            "conversation.controlStripLabel": "View service details",
            "conversation.conversationClosed": "Conversation closed",
            "conversation.emojiDelete": "Delete",
            "conversation.imageLoadError": "Could not load the image",
            "conversation.imageRetry": "Try again",
            "conversation.imageViewerClose": "Close",
        };
        for (const [key, enValue] of Object.entries(expectedEn)) {
            expect(flatCatalogs["en-US"][key]).toBe(enValue);
            const ptValue = flatCatalogs["pt-BR"][key];
            expect(ptValue).toBeTruthy();
            expect(ptValue).not.toBe(enValue);
            expect(ptValue).not.toBe(key);
        }
    });
});
