import { getLocale, translate } from "../../i18n";
import { formatTime } from "../../i18n/format";

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

export function capitalize(text: string): string {
    if (text.length === 0) return text;
    return text.charAt(0).toLocaleUpperCase(getLocale()) + text.slice(1);
}

export type PageDateParts = {
    weekday: string;
    day: string;
};

export function pageDateParts(at: Date): PageDateParts {
    const locale = getLocale();
    const weekdayText = new Intl.DateTimeFormat(locale, { weekday: "long" }).format(at);
    const plainWeekday = locale === "pt-BR" ? weekdayText.replace("-feira", "") : weekdayText;
    const day = new Intl.DateTimeFormat(locale, {
        day: "numeric",
        month: "long",
    }).format(at);
    return { weekday: capitalize(plainWeekday), day };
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
    const days = Math.round(elapsed / DAY_MS);
    if (days === 1) return translate("home.agoYesterday");
    return translate("home.agoDays", { count: days });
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
    if (!sameDay) return relativeText(at, now);
    if (getLocale() === "en-US") {
        return new Intl.DateTimeFormat("en-US", {
            hour: "numeric",
            minute: "2-digit",
        }).format(at);
    }
    return formatTime(at);
}

export function shortDate(at: number): string {
    const locale = getLocale();
    return new Intl.DateTimeFormat(
        locale,
        locale === "pt-BR"
            ? { day: "2-digit", month: "2-digit" }
            : { day: "numeric", month: "short" },
    ).format(at);
}
