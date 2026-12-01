import { getLocale, translate } from "../../i18n";
import { formatTime } from "../../i18n/format";

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

export function capitalize(text: string): string {
    if (text.length === 0) return text;
    return text.charAt(0).toLocaleUpperCase(getLocale()) + text.slice(1);
}

export function pageDate(at: Date): string {
    const locale = getLocale();
    const text = new Intl.DateTimeFormat(locale, {
        weekday: "long",
        day: "numeric",
        month: "long",
    }).format(at);
    const plain = locale === "pt-BR" ? text.replace("-feira", "") : text;
    return capitalize(plain);
}

export function shortAgo(at: number, now: number = Date.now()): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < MINUTE_MS) return translate("home.agoNow");
    if (elapsed < HOUR_MS) {
        return translate("home.agoMinutes", { count: Math.round(elapsed / MINUTE_MS) });
    }
    if (elapsed < DAY_MS) {
        return translate("home.agoHours", { count: Math.round(elapsed / HOUR_MS) });
    }
    return translate("home.agoDays", { count: Math.round(elapsed / DAY_MS) });
}

export function relativeText(at: number, now: number = Date.now()): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < HOUR_MS) return shortAgo(at, now);
    const format = new Intl.RelativeTimeFormat(getLocale(), { numeric: "auto" });
    if (elapsed < DAY_MS) {
        return format.format(-Math.round(elapsed / HOUR_MS), "hour");
    }
    return format.format(-Math.round(elapsed / DAY_MS), "day");
}

export function relativeLabel(at: number, now: number = Date.now()): string {
    return capitalize(relativeText(at, now));
}

export function activityTime(at: number, now: number = Date.now()): string {
    const sameDay = new Date(at).toDateString() === new Date(now).toDateString();
    return sameDay ? formatTime(at) : relativeLabel(at, now);
}

export function shortDate(at: number): string {
    return new Intl.DateTimeFormat(getLocale(), {
        day: "2-digit",
        month: "2-digit",
    }).format(at);
}
