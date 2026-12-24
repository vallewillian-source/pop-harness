import { describe, expect, it } from "vitest";
import { IDIOMAS, languageForLocale } from "../../../api/instructions";
import { forceLocale } from "../../../i18n";
import { promptLocaleOf } from "../../../i18n/prompt";
import { emptyDraft } from "./wizardTypes";

describe("emptyDraft language", () => {
    it("starts in English on an English screen", () => {
        forceLocale("en-US");

        const draft = emptyDraft();

        expect(draft.language).toBe("en");
        expect(promptLocaleOf(draft.language)).toBe("en");
        expect(IDIOMAS.some((item) => item.value === draft.language)).toBe(true);
    });

    it("starts in pt-BR on a Portuguese screen", () => {
        forceLocale("pt-BR");

        const draft = emptyDraft();

        expect(draft.language).toBe("pt-BR");
        expect(promptLocaleOf(draft.language)).toBe("pt-BR");
        expect(IDIOMAS.some((item) => item.value === draft.language)).toBe(true);
    });

    it("follows the screen language again after it changes", () => {
        forceLocale("pt-BR");
        expect(emptyDraft().language).toBe("pt-BR");

        forceLocale("en-US");
        expect(emptyDraft().language).toBe("en");
    });
});

describe("languageForLocale", () => {
    it("maps every screen locale to an instruction language in IDIOMAS", () => {
        expect(languageForLocale("en-US")).toBe("en");
        expect(languageForLocale("pt-BR")).toBe("pt-BR");
        for (const locale of ["en-US", "pt-BR"] as const) {
            expect(IDIOMAS.some((item) => item.value === languageForLocale(locale))).toBe(true);
        }
    });
});
