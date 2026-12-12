import { useSyncExternalStore, type ReactNode } from "react";
import { flatCatalogs, type TranslationKey } from "./catalog";
import {
    formatCurrency,
    formatDate,
    formatDateTime,
    formatNumber,
    formatTime,
} from "./format";
import type { I18n, Locale, LocaleMeta, TranslationParams } from "./types";

const STORAGE_KEY = "poph-console.locale";
const DEFAULT_LOCALE: Locale = "en-US";

export const LOCALES: Record<Locale, LocaleMeta> = {
    "pt-BR": { short: "PT" },
    "en-US": { short: "EN" },
};

const listeners = new Set<() => void>();

function isLocale(value: unknown): value is Locale {
    return value === "pt-BR" || value === "en-US";
}

function readStoredLocale(): Locale | null {
    try {
        const stored = globalThis.localStorage?.getItem(STORAGE_KEY);
        return isLocale(stored) ? stored : null;
    } catch {
        return null;
    }
}

function navigatorLocale(): Locale | null {
    try {
        const nav = globalThis.navigator;
        const languages =
            nav?.languages && nav.languages.length > 0
                ? [...nav.languages]
                : nav?.language
                  ? [nav.language]
                  : [];
        for (const tag of languages) {
            const lowered = tag?.toLowerCase();
            if (lowered?.startsWith("pt")) return "pt-BR";
            if (lowered?.startsWith("en")) return "en-US";
        }
    } catch {
        return null;
    }
    return null;
}

function clearStoredLocale(): void {
    try {
        globalThis.localStorage?.removeItem(STORAGE_KEY);
    } catch {
        return;
    }
}

function persistLocale(locale: Locale): void {
    try {
        globalThis.localStorage?.setItem(STORAGE_KEY, locale);
    } catch {
        return;
    }
}

function interpolate(template: string, params?: TranslationParams): string {
    if (!params) return template;
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

const storedAtBoot = readStoredLocale();
let explicit = storedAtBoot !== null;
let current: Locale = storedAtBoot ?? navigatorLocale() ?? DEFAULT_LOCALE;

export function getLocale(): Locale {
    return current;
}

export function hasExplicitLocale(): boolean {
    return explicit;
}

export function translate(key: TranslationKey, params?: TranslationParams): string {
    const template =
        flatCatalogs[current][key] ?? flatCatalogs[DEFAULT_LOCALE][key] ?? key;
    return interpolate(template, params);
}

function applyDocument(locale: Locale): void {
    if (typeof document === "undefined") return;
    document.documentElement.lang = locale;
}

function changeLocale(locale: Locale): void {
    if (locale === current) {
        applyDocument(locale);
        return;
    }
    current = locale;
    applyDocument(locale);
    listeners.forEach((listener) => listener());
}

export function setLocale(locale: Locale): void {
    if (!isLocale(locale)) return;
    persistLocale(locale);
    explicit = true;
    changeLocale(locale);
}

export function applyServerLocale(value: unknown): boolean {
    if (explicit || !isLocale(value)) return false;
    if (value === current) return true;
    changeLocale(value);
    return true;
}

export function forceLocale(locale: Locale): void {
    if (!isLocale(locale)) return;
    explicit = false;
    clearStoredLocale();
    changeLocale(locale);
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

function getSnapshot(): Locale {
    return current;
}

function getServerSnapshot(): Locale {
    return DEFAULT_LOCALE;
}

export function useLocale(): Locale {
    return useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);
}

export function useI18n(): I18n {
    useLocale();
    return {
        locale: current,
        setLocale,
        translate,
        formatDate,
        formatDateTime,
        formatTime,
        formatNumber,
        formatCurrency,
    };
}

export function I18nProvider({ children }: { children: ReactNode }): ReactNode {
    useLocale();
    return children;
}

applyDocument(current);
