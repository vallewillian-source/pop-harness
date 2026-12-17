import { getLocale } from "./index";

export type DateInput = Date | number | string;

function toDate(value: DateInput): Date {
    return value instanceof Date ? value : new Date(value);
}

export function formatDate(value: DateInput): string {
    return new Intl.DateTimeFormat(getLocale(), {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
    }).format(toDate(value));
}

export function formatDateTime(value: DateInput): string {
    return new Intl.DateTimeFormat(getLocale(), {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
    }).format(toDate(value));
}

export function formatTime(value: DateInput): string {
    return new Intl.DateTimeFormat(getLocale(), {
        hour: "2-digit",
        minute: "2-digit",
    }).format(toDate(value));
}

export function formatNumber(value: number, options?: Intl.NumberFormatOptions): string {
    return new Intl.NumberFormat(getLocale(), options).format(value);
}

export function formatCurrency(value: number, currency = "BRL"): string {
    return new Intl.NumberFormat(getLocale(), { style: "currency", currency }).format(value);
}

export function formatPhone(value: string | null | undefined): string {
    if (value === null || value === undefined) return "";
    const trimmed = value.trim();
    if (/[@a-z]/i.test(trimmed)) return trimmed;
    const plus = trimmed.startsWith("+");
    const digits = (plus ? trimmed.slice(1) : trimmed).replace(/[ .()-]/g, "");
    if (!/^[0-9]*$/.test(digits)) return trimmed;
    const length = digits.length;
    if (digits.startsWith("55") && (length === 12 || length === 13)) {
        const split = length === 13 ? 5 : 4;
        const number = digits.slice(4);
        return `+55 (${digits.slice(2, 4)}) ${number.slice(0, split)}-${number.slice(split)}`;
    }
    if (plus && length === 11 && digits.startsWith("1")) {
        return `+1 (${digits.slice(1, 4)}) ${digits.slice(4, 7)}-${digits.slice(7)}`;
    }
    if ((plus || length >= 12) && length >= 8 && length <= 15) {
        return `+${digits}`;
    }
    return trimmed;
}
