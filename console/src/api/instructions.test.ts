import { describe, expect, it } from "vitest";
import { defaultStructured, normalizeStructured } from "./instructions";

describe("server default for saved agents", () => {
    it("keeps the pt-BR default structured language", () => {
        expect(defaultStructured().tone.language).toBe("pt-BR");
    });

    it("keeps a missing language at the server default", () => {
        expect(normalizeStructured({}).tone.language).toBe("pt-BR");
        expect(normalizeStructured({ tone: {} }).tone.language).toBe("pt-BR");
    });
});

describe("existing agent language", () => {
    it.each(["pt-BR", "en", "en-US", "es"])("preserves the saved language %s unchanged", (language) => {
        const normalized = normalizeStructured({ tone: { language } });

        expect(normalized.tone.language).toBe(language);
    });
});
