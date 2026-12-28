import type { Key } from "../clip";

export const SCRIBBLE = { width: 128, waves: 5, height: 10 } as const;

export function scribblePoint(progress: number): { x: number; y: number } {
    return {
        x: progress * SCRIBBLE.width,
        y: -SCRIBBLE.height * Math.sin(progress * SCRIBBLE.waves * 2 * Math.PI) * (0.72 + 0.28 * Math.cos(progress * 11)),
    };
}

export function scribblePath(): string {
    let path = "M0 0";
    for (let index = 1; index <= 60; index += 1) {
        const point = scribblePoint(index / 60);
        path += `L${point.x.toFixed(1)} ${point.y.toFixed(1)}`;
    }
    return path;
}

export function scribbleLength(): number {
    const points = Array.from({ length: 61 }, (_, index) => scribblePoint(index / 60));
    return points.slice(1).reduce((sum, point, index) => {
        const before = points[index] as { x: number; y: number };
        return sum + Math.hypot(point.x - before.x, point.y - before.y);
    }, 0);
}

export function bake(from: number, to: number, step: number, at: (time: number) => number): Key[] {
    const count = Math.max(1, Math.round((to - from) / step));
    return Array.from({ length: count + 1 }, (_, index) => {
        const time = from + ((to - from) * index) / count;
        return [time, at(time), "linear"] as const;
    });
}
