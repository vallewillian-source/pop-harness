jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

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
