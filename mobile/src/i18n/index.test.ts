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

    it("carries the connection and conversation texts in both locales", () => {
        const expected: Record<string, [string, string]> = {
            "shell.connecting": ["Conectando…", "Connecting…"],
            "shell.reconnecting": ["Reconectando…", "Reconnecting…"],
            "shell.tryNow": ["Tentar agora", "Try now"],
            "shell.noConnection": ["Sem conexão", "No connection"],
            "shell.reconnect": ["Reconectar", "Reconnect"],
            "conversation.controlStripLabel": ["Ver detalhes do atendimento", "View service details"],
            "conversation.conversationClosed": ["Conversa encerrada", "Conversation closed"],
            "conversation.emojiDelete": ["Apagar", "Delete"],
            "conversation.imageLoadError": ["Não foi possível carregar a imagem", "Could not load the image"],
            "conversation.imageRetry": ["Tentar novamente", "Try again"],
            "conversation.imageViewerClose": ["Fechar", "Close"],
        };
        for (const [key, [ptValue, enValue]] of Object.entries(expected)) {
            expect(flatCatalogs["pt-BR"][key]).toBe(ptValue);
            expect(flatCatalogs["en-US"][key]).toBe(enValue);
        }
    });
});
