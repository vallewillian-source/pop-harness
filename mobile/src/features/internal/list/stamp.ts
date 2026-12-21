export type InternalTranslate = (
    key: string,
    params?: Record<string, string | number>,
) => string;

export function compactInternalStamp(
    at: number,
    now: number,
    translate: InternalTranslate,
): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < 60_000) return translate("inbox.relativeNow");
    if (elapsed >= 24 * 3_600_000 && elapsed < 48 * 3_600_000) {
        return translate("inbox.relativeYesterday");
    }
    const minutes = Math.floor(elapsed / 60_000);
    if (minutes < 60) return translate("inbox.durationMinutes", { count: minutes });
    if (minutes < 24 * 60) {
        return translate("inbox.durationHours", { count: Math.floor(minutes / 60) });
    }
    return translate("inbox.durationDays", { count: Math.floor(minutes / (24 * 60)) });
}

export function internalTime(at: number, locale: string): string {
    return new Intl.DateTimeFormat(locale, {
        hour: "2-digit",
        minute: "2-digit",
    }).format(new Date(at));
}

export function internalDate(at: number, locale: string): string {
    return new Intl.DateTimeFormat(locale, {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
    }).format(new Date(at));
}
