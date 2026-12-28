import { COMPACT_LIMIT } from "./limits";
import { clamp } from "./ease";
import type { Box } from "./props";

const COMPACT: Box = [-116, -122, 116, 110];
const ROOMY: Box = [-130, -146, 130, 114];

export const BLEED = { top: 0.25, side: 0.25, end: 0.2, bottom: 0.2 } as const;

const viewOf = (size: number) => (size <= COMPACT_LIMIT ? COMPACT : ROOMY);

export function viewBoxFor(size: number): string {
    const [left, top, right, bottom] = viewOf(size);
    return `${left} ${top} ${right - left} ${bottom - top}`;
}

export function frameFor(size: number): Box {
    const [left, top, right, bottom] = viewOf(size);
    const side = right - left;
    return [
        left - side * BLEED.side,
        top - side * BLEED.top,
        right + side * BLEED.end,
        bottom + side * BLEED.bottom,
    ];
}

export function featureScale(size: number): number {
    return clamp(1 + (64 - size) / 90, 1, 1.32);
}
