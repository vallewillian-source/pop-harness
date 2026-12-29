export type Ease = (progress: number) => number;

export const clamp = (value: number, low = 0, high = 1) =>
    value < low ? low : value > high ? high : value;

export const mix = (from: number, to: number, progress: number) => from + (to - from) * progress;

function bezier(x1: number, y1: number, x2: number, y2: number): Ease {
    const axis = (a: number, b: number, t: number) => {
        const u = 1 - t;
        return 3 * u * u * t * a + 3 * u * t * t * b + t * t * t;
    };
    const samples = 80;
    const table = new Float64Array(samples + 1);
    for (let index = 1; index < samples; index += 1) {
        const x = index / samples;
        let low = 0;
        let high = 1;
        for (let step = 0; step < 26; step += 1) {
            const middle = (low + high) / 2;
            if (axis(x1, x2, middle) < x) low = middle;
            else high = middle;
        }
        table[index] = axis(y1, y2, (low + high) / 2);
    }
    table[samples] = 1;
    return (progress) => {
        const position = clamp(progress) * samples;
        const index = Math.min(samples - 1, Math.floor(position));
        return mix(table[index] as number, table[index + 1] as number, position - index);
    };
}

export const EASES = {
    enter: bezier(0.16, 1, 0.3, 1),
    exit: bezier(0.6, 0, 0.85, 0.2),
    move: bezier(0.6, 0, 0.12, 1),
    soft: bezier(0.4, 0, 0.4, 1),
    sway: (t: number) => 0.5 - 0.5 * Math.cos(Math.PI * clamp(t)),
    rise: (t: number) => 1 - (1 - t) * (1 - t),
    fall: (t: number) => t * t,
    settle: (t: number) =>
        t >= 1 ? 1 : 1 - Math.exp(-4.6 * t) * Math.cos(11.5 * t) * (1 - t * t),
    spring: (t: number) =>
        t >= 1 ? 1 : 1 - Math.exp(-6 * t) * (Math.cos(8 * t) + 0.75 * Math.sin(8 * t)) * (1 - t * t),
    linear: (t: number) => t,
    hold: (t: number) => (t >= 1 ? 1 : 0),
} satisfies Record<string, Ease>;

export type EaseName = keyof typeof EASES;
