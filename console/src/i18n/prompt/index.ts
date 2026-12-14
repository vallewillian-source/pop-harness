import { enPromptText } from "./en";
import { esPromptText } from "./es";
import { ptBRPromptText } from "./pt-BR";

export type PromptLocaleId = "en" | "pt-BR" | "es";

export type PromptTemplateText = {
    does: string;
    doesNot: string;
};

export type PromptText = {
    templates: {
        clinic: PromptTemplateText;
        store: PromptTemplateText;
        services: PromptTemplateText;
    };
    principlesHeading: string;
    fallbackSayDontKnow: string;
    fallbackTransfer: string;
    fallbackEscalate: string;
    scopeHeading: string;
    scopeDoesLabel: string;
    scopeDoesNotLabel: string;
    doesHeading: string;
    doesNotHeading: string;
};

export const PROMPT_TEXT: Record<PromptLocaleId, PromptText> = {
    en: enPromptText,
    "pt-BR": ptBRPromptText,
    es: esPromptText,
};

export function promptLocaleOf(language: string): PromptLocaleId {
    const normalized = language.trim().toLowerCase().replace(/_/g, "-");
    if (
        normalized === "portuguese" ||
        normalized === "brazilian portuguese" ||
        normalized.startsWith("pt")
    ) {
        return "pt-BR";
    }
    if (normalized === "spanish" || normalized.startsWith("es")) {
        return "es";
    }
    return "en";
}

export function promptTextOf(language: string): PromptText {
    return PROMPT_TEXT[promptLocaleOf(language)];
}
