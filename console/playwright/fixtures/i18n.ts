import { flatCatalogs, type TranslationKey } from "../../src/i18n/catalog";

export type Tx = TranslationKey;

export type TxParams = Record<string, string | number>;

function interpolate(template: string, params?: TxParams): string {
    if (!params) {
        return template;
    }
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

export function t(key: TranslationKey, params?: TxParams): string {
    const template = flatCatalogs["en-US"][key] ?? key;
    return interpolate(template, params);
}

export function tPt(key: TranslationKey, params?: TxParams): string {
    const template = flatCatalogs["pt-BR"][key] ?? key;
    return interpolate(template, params);
}
