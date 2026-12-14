import { describe, expect, it } from "vitest";
import { defaultStructured, type Structured } from "../../../api/instructions";
import { flatCatalogs } from "../../../i18n/catalog";
import { PROMPT_TEXT, promptTextOf, type PromptLocaleId } from "../../../i18n/prompt";
import { composeMarkdown, structuredFromMarkdown } from "./instructionsDraft";

const DOES = "Answers questions and books appointments.";
const DOES_NOT = "Never promises discounts.";

function structured(language: string): Structured {
    const value = defaultStructured();
    value.identity.name = "Ana";
    value.identity.company = "Aurora Clinic";
    value.tone.language = language;
    value.scope.does = DOES;
    value.scope.does_not = DOES_NOT;
    return value;
}

const LOCALES: readonly PromptLocaleId[] = ["en", "pt-BR", "es"];

describe("prompt catalogue templates", () => {
    it("matches the UI catalogue strings for en and pt-BR", () => {
        const en = promptTextOf("en").templates;
        const enFlat = flatCatalogs["en-US"];
        expect(en.clinic.does).toBe(enFlat["agentWizard.tplClinicDoes"]);
        expect(en.clinic.doesNot).toBe(enFlat["agentWizard.tplClinicDoesNot"]);
        expect(en.store.does).toBe(enFlat["agentWizard.tplStoreDoes"]);
        expect(en.store.doesNot).toBe(enFlat["agentWizard.tplStoreDoesNot"]);
        expect(en.services.does).toBe(enFlat["agentWizard.tplServicesDoes"]);
        expect(en.services.doesNot).toBe(enFlat["agentWizard.tplServicesDoesNot"]);

        const pt = promptTextOf("pt-BR").templates;
        const ptFlat = flatCatalogs["pt-BR"];
        expect(pt.clinic.does).toBe(ptFlat["agentWizard.tplClinicDoes"]);
        expect(pt.clinic.doesNot).toBe(ptFlat["agentWizard.tplClinicDoesNot"]);
        expect(pt.store.does).toBe(ptFlat["agentWizard.tplStoreDoes"]);
        expect(pt.store.doesNot).toBe(ptFlat["agentWizard.tplStoreDoesNot"]);
        expect(pt.services.does).toBe(ptFlat["agentWizard.tplServicesDoes"]);
        expect(pt.services.doesNot).toBe(ptFlat["agentWizard.tplServicesDoesNot"]);
    });

    it("has no fallback between languages", () => {
        const texts = LOCALES.map((locale) => PROMPT_TEXT[locale]);
        for (const [index, text] of texts.entries()) {
            for (const [otherIndex, other] of texts.entries()) {
                if (index === otherIndex) continue;
                expect(text.scopeHeading).not.toBe(other.scopeHeading);
                expect(text.doesHeading).not.toBe(other.doesHeading);
                expect(text.templates.clinic.does).not.toBe(other.templates.clinic.does);
            }
        }
    });
});

describe("composeMarkdown seed headings", () => {
    it("uses reply-language headings in the three languages", () => {
        for (const locale of LOCALES) {
            const seed = composeMarkdown(structured(locale), "", "");
            expect(seed).toContain(`## ${PROMPT_TEXT[locale].doesHeading}`);
            expect(seed).toContain(`## ${PROMPT_TEXT[locale].doesNotHeading}`);
            for (const other of LOCALES) {
                if (other === locale) continue;
                expect(seed).not.toContain(`## ${PROMPT_TEXT[other].doesNotHeading}`);
            }
        }
    });

    it("round-trips the seed through the converter in the three languages", () => {
        for (const locale of LOCALES) {
            const seed = composeMarkdown(structured(locale), "", "");
            const parsed = structuredFromMarkdown(seed, defaultStructured());
            expect(parsed.found).toBe(true);
            expect(parsed.value.scope.does).toBe(DOES);
            expect(parsed.value.scope.does_not).toBe(DOES_NOT);
        }
    });
});

describe("structuredFromMarkdown composed outputs", () => {
    it("recognizes the composed scope headings and labels in the three languages", () => {
        for (const locale of LOCALES) {
            const text = PROMPT_TEXT[locale];
            const composed = [
                "# Ana — Aurora Clinic",
                "",
                text.scopeHeading,
                `${text.scopeDoesLabel} ${DOES}`,
                `${text.scopeDoesNotLabel} ${DOES_NOT}`,
                "",
            ].join("\n");

            const parsed = structuredFromMarkdown(composed, defaultStructured());
            expect(parsed.found).toBe(true);
            expect(parsed.value.scope.does).toBe(DOES);
            expect(parsed.value.scope.does_not).toBe(DOES_NOT);

            const reseeded = structured(locale);
            reseeded.scope.does = parsed.value.scope.does;
            reseeded.scope.does_not = parsed.value.scope.does_not;
            const reparsed = structuredFromMarkdown(
                composeMarkdown(reseeded, "", ""),
                defaultStructured(),
            );
            expect(reparsed.value.scope.does).toBe(DOES);
            expect(reparsed.value.scope.does_not).toBe(DOES_NOT);
        }
    });
});
