import { useSyncExternalStore, type ReactNode } from "react";
import { platform } from "@console/platform";
import { flatCatalogs } from "./catalog";

export type Locale = "pt-BR" | "en-US";
export type TranslationParams = Record<string, string | number>;

const STORAGE_KEY = "poph-console.locale";
const FALLBACK_LOCALE: Locale = "pt-BR";

const listeners = new Set<() => void>();

export function isLocale(value: unknown): value is Locale {
    return value === "pt-BR" || value === "en-US";
}

export function storedLocale(): Locale | null {
    try {
        const stored = platform().storage.getItem(STORAGE_KEY);
        return isLocale(stored) ? stored : null;
    } catch {
        return null;
    }
}

export function resolveLocale(stored: unknown, configDefault: unknown): Locale {
    if (isLocale(stored)) return stored;
    if (isLocale(configDefault)) return configDefault;
    return FALLBACK_LOCALE;
}

let explicit = false;
let current: Locale = FALLBACK_LOCALE;

export function getLocale(): Locale {
    return current;
}

export function hasExplicitLocale(): boolean {
    return explicit;
}

function persistLocale(locale: Locale): void {
    try {
        platform().storage.setItem(STORAGE_KEY, locale);
    } catch {
        return;
    }
}

function changeLocale(locale: Locale): void {
    if (locale === current) return;
    current = locale;
    listeners.forEach((listener) => listener());
}

export function setLocale(locale: Locale): void {
    if (!isLocale(locale)) return;
    explicit = true;
    persistLocale(locale);
    changeLocale(locale);
}

export function applyDefaultLocale(configDefault: unknown): Locale {
    const resolved = resolveLocale(storedLocale(), configDefault);
    if (!explicit) changeLocale(resolved);
    return current;
}

function interpolate(template: string, params?: TranslationParams): string {
    if (!params) return template;
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

export function translate(key: string, params?: TranslationParams): string {
    const template = flatCatalogs[current][key] ?? flatCatalogs["en-US"][key] ?? key;
    return interpolate(template, params);
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function useLocale(): Locale {
    return useSyncExternalStore(subscribe, getLocale, () => FALLBACK_LOCALE);
}

export function useI18n() {
    const locale = useLocale();
    return { locale, setLocale, translate };
}

export function I18nProvider({ children }: { children: ReactNode }): ReactNode {
    useLocale();
    return children;
}
