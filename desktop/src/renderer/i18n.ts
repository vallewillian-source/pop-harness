import enUS from "../i18n/en-US/catalogue.json";
import ptBR from "../i18n/pt-BR/catalogue.json";
import type { Locale } from "../shared/bridge";

export type { Locale };

export type TranslationKey = keyof typeof enUS;

export type TranslateParams = Record<string, string | number>;

export type Translator = (key: TranslationKey, params?: TranslateParams) => string;

const EN: Record<TranslationKey, string> = enUS;

const PT: Record<TranslationKey, string> = ptBR;

const CATALOGUES: Record<Locale, Record<TranslationKey, string>> = {
    "en-US": EN,
    "pt-BR": PT,
};

const PLACEHOLDER_PATTERN = /\{([A-Za-z0-9_]+)\}/g;

export function resolveLocale(value: unknown): Locale {
    return value === "pt-BR" ? "pt-BR" : "en-US";
}

export function createTranslator(locale: Locale): Translator {
    const table = CATALOGUES[locale] ?? CATALOGUES["en-US"];
    return (key, params) => {
        const template = table[key] ?? CATALOGUES["en-US"][key] ?? key;
        if (params === undefined) {
            return template;
        }
        return template.replace(PLACEHOLDER_PATTERN, (match, name: string) => {
            const value = params[name];
            return value === undefined ? match : String(value);
        });
    };
}
