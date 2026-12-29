import { easterOf } from "../almanac";
import type { Cue } from "../clip";

export type Simulation = { at: Date; now: () => Date };

export type Occasion = Exclude<Cue, "long" | "risk" | "waiting" | "spree">;

export function simulate(at: Date | null): Simulation | null {
    if (at === null) return null;
    const started = Date.now();
    return { at, now: () => new Date(at.getTime() + Date.now() - started) };
}

export function occasionsOf(year: number): { cue: Occasion; at: Date }[] {
    const on = (month: number, day: number, hour = 14) => new Date(year, month - 1, day, hour);
    const easter = easterOf(year);
    const around = (days: number) => new Date(year, easter.getMonth(), easter.getDate() + days, 14);
    return [
        { cue: "morning", at: on(3, 10, 7) },
        { cue: "night", at: on(3, 10, 2) },
        { cue: "new-year", at: on(1, 1) },
        { cue: "carnival", at: around(-47) },
        { cue: "easter", at: around(0) },
        { cue: "june", at: on(6, 24) },
        { cue: "customer", at: on(9, 15) },
        { cue: "children", at: on(10, 12) },
        { cue: "halloween", at: on(10, 31) },
        { cue: "christmas", at: on(12, 25) },
    ];
}

const two = (value: number) => String(value).padStart(2, "0");

export function toField(date: Date): string {
    const day = `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
    return `${day}T${two(date.getHours())}:${two(date.getMinutes())}`;
}

export function fromField(value: string): Date | null {
    const date = new Date(value);
    return Number.isFinite(date.getTime()) ? date : null;
}
