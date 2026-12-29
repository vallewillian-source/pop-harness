import type { Cue } from "./clip";

export const DATE_CUES: ReadonlySet<Cue> = new Set([
    "new-year",
    "carnival",
    "easter",
    "june",
    "customer",
    "children",
    "halloween",
    "christmas",
]);
export const HOUR_CUES: ReadonlySet<Cue> = new Set(["morning", "night"]);

const DAY_MS = 24 * 60 * 60 * 1000;

export function easterOf(year: number): Date {
    const golden = year % 19;
    const century = Math.floor(year / 100);
    const rest = year % 100;
    const shift = century - Math.floor(century / 4) - Math.floor((century - Math.floor((century + 8) / 25) + 1) / 3) + 15;
    const moon = (19 * golden + shift) % 30;
    const weekday = (32 + 2 * (century % 4) + 2 * Math.floor(rest / 4) - moon - (rest % 4)) % 7;
    const late = Math.floor((golden + 11 * moon + 22 * weekday) / 451);
    const count = moon + weekday - 7 * late + 114;
    return new Date(year, Math.floor(count / 31) - 1, (count % 31) + 1);
}

const isBrazilian = (locale: string) => locale.toLowerCase() === "pt-br";

function dateCue(now: Date, locale: string): Cue | null {
    const month = now.getMonth() + 1;
    const day = now.getDate();
    if ((month === 12 && day === 31) || (month === 1 && day === 1)) return "new-year";
    if (month === 12 && (day === 24 || day === 25)) return "christmas";
    if (month === 10 && day === 31) return "halloween";
    const midnight = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
    const fromEaster = Math.round((midnight(now) - midnight(easterOf(now.getFullYear()))) / DAY_MS);
    if (fromEaster === 0) return "easter";
    if (!isBrazilian(locale)) return null;
    if (fromEaster >= -50 && fromEaster <= -47) return "carnival";
    if (month === 6 && (day === 23 || day === 24)) return "june";
    if (month === 9 && day === 15) return "customer";
    if (month === 10 && day === 12) return "children";
    return null;
}

export function cuesAt(now: Date, locale: string): Cue[] {
    const cues: Cue[] = [];
    const date = dateCue(now, locale);
    if (date !== null) cues.push(date);
    const hour = now.getHours();
    if (hour >= 5 && hour < 9) cues.push("morning");
    if (hour < 5) cues.push("night");
    return cues;
}
