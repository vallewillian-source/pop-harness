import type { Key, PropUse } from "../clip";
import type { EaseName } from "../ease";

export const part = (node: SVGGElement, name: string) => node.querySelector<SVGElement>(`[data-part="${name}"]`);

export function fall(at: number, from: number, to: number, bounce = 16, time = 320): Key[] {
    return [
        [at, from],
        [at + time, to, "fall"],
        [at + time + 120, to - bounce, "rise"],
        [at + time + 240, to, "fall"],
        [at + time + 300, to - bounce * 0.25, "rise"],
        [at + time + 360, to, "fall"],
    ];
}

export function thud(at: number, depth = 0.8): Key[] {
    return [
        [at - 60, 1.12, "soft"],
        [at + 45, depth, "enter"],
        [at + 420, 1, "settle"],
    ];
}

export function hop(at: number, height: number, base = 0, time = 150): Key[] {
    return [
        [at, base],
        [at + time, base - height, "rise"],
        [at + time * 2, base, "fall"],
    ];
}

export function spring(at: number, depth = 0.88, reach = 1.08, time = 150): Key[] {
    return [
        [at - 170, 1],
        [at, depth, "soft"],
        [at + time * 0.7, reach, "enter"],
        [at + time * 1.8, 1.01, "soft"],
        [at + time * 2 + 60, depth + 0.03, "enter"],
        [at + time * 2 + 480, 1, "settle"],
    ];
}

export const DUO = { k: 0.76, x: -44 } as const;

export function step(at: number, home: number, away: number, out: number): Key[] {
    return [
        [at, home],
        [at + 460, away, "soft"],
        [out, away],
        [out + 480, home, "soft"],
    ];
}

export type PropMove = PropUse["move"];

export function swell(at: number, out: number, size = 1): PropMove {
    return {
        k: [[at, 0], [at + 280, size, "enter"], [out, size], [out + 280, 0, "exit"]],
        stretch: [[at + 160, 1.16], [at + 320, 0.9, "soft"], [at + 620, 1, "settle"]],
    };
}

export function shown(from: number, to: number): Key[] {
    return [
        [from - 1, 0],
        [from, 1, "hold"],
        [to, 1],
        [to + 1, 0, "hold"],
    ];
}

export function wave(at: number, count: number, half: number, reach: number, home = 0, fade = 0): Key[] {
    return [
        [at, home],
        ...Array.from({ length: count }, (_, index): Key => [
            at + half * (index + 1),
            home + (index % 2 ? -1 : 1) * reach * (1 - (fade * index) / count),
            "sway",
        ]),
        [at + half * (count + 1), home, "sway"],
    ];
}

export type Stop = readonly [time: number, x: number, y: number, ease?: EaseName];

export function flight(stops: readonly Stop[]): { x: Key[]; y: Key[] } {
    return {
        x: stops.map(([time, x, , ease = "sway"]): Key => [time, x, ease]),
        y: stops.map(([time, , y, ease = "sway"]): Key => [time, y, ease]),
    };
}
