import type { Locale } from "../i18n/types";

export type ContactDateInput = Date | number | string;

function digitsOf(value: string): string {
    return value.replace(/\D/g, "");
}

export function formatContactPhone(phone: string | null | undefined): string {
    if (phone === null || phone === undefined) return "";
    const trimmed = phone.trim();
    if (trimmed === "") return "";
    if (/[@a-z]/i.test(trimmed)) return trimmed;
    if (!/^\+?[0-9 .()-]+$/.test(trimmed)) return trimmed;
    const digits = digitsOf(trimmed);
    if (digits.startsWith("55") && (digits.length === 12 || digits.length === 13)) {
        const split = digits.length === 13 ? 5 : 4;
        const area = digits.slice(2, 4);
        const number = digits.slice(4);
        return `+55 (${area}) ${number.slice(0, split)}-${number.slice(split)}`;
    }
    if (digits.length >= 8 && digits.length <= 15) {
        return `+${digits}`;
    }
    return trimmed;
}

export function formatContactDate(value: ContactDateInput, locale: Locale): string {
    const date = value instanceof Date ? value : new Date(value);
    if (date.getTime() !== date.getTime()) return "";
    return new Intl.DateTimeFormat(locale, {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
    }).format(date);
}

export function formatContactDateTime(value: ContactDateInput, locale: Locale): string {
    const date = value instanceof Date ? value : new Date(value);
    if (date.getTime() !== date.getTime()) return "";
    return new Intl.DateTimeFormat(locale, {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
    }).format(date);
}
