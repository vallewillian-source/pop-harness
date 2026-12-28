import { COMPACT_LIMIT } from "./limits";
import { clamp } from "./ease";

export function viewBoxFor(size: number): string {
    return size <= COMPACT_LIMIT ? "-116 -122 232 232" : "-130 -146 260 260";
}

export function featureScale(size: number): number {
    return clamp(1 + (64 - size) / 90, 1, 1.32);
}
