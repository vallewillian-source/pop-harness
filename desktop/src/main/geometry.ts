import {
    WINDOW_DEFAULT_HEIGHT,
    WINDOW_DEFAULT_WIDTH,
    WINDOW_MIN_HEIGHT,
    WINDOW_MIN_WIDTH,
} from "./constants.js";

export type Rect = {
    x: number;
    y: number;
    width: number;
    height: number;
};

export type WindowBounds = Rect;

const MIN_VISIBLE_WIDTH = 100;
const MIN_VISIBLE_HEIGHT = 50;

function isFiniteNumber(value: unknown): value is number {
    return typeof value === "number" && Number.isFinite(value);
}

export function normalizeWindowBounds(input: unknown): WindowBounds | null {
    if (typeof input !== "object" || input === null || Array.isArray(input)) {
        return null;
    }
    const record = input as Record<string, unknown>;
    const x = record["x"];
    const y = record["y"];
    const width = record["width"];
    const height = record["height"];
    if (!isFiniteNumber(x) || !isFiniteNumber(y) || !isFiniteNumber(width) || !isFiniteNumber(height)) {
        return null;
    }
    if (width <= 0 || height <= 0) {
        return null;
    }
    return { x, y, width, height };
}

function intersectionSize(a: Rect, b: Rect): { width: number; height: number } {
    const left = Math.max(a.x, b.x);
    const right = Math.min(a.x + a.width, b.x + b.width);
    const top = Math.max(a.y, b.y);
    const bottom = Math.min(a.y + a.height, b.y + b.height);
    return {
        width: Math.max(0, right - left),
        height: Math.max(0, bottom - top),
    };
}

export function isBoundsVisible(bounds: WindowBounds, workAreas: readonly Rect[]): boolean {
    for (const area of workAreas) {
        const overlap = intersectionSize(bounds, area);
        if (overlap.width >= MIN_VISIBLE_WIDTH && overlap.height >= MIN_VISIBLE_HEIGHT) {
            return true;
        }
    }
    return false;
}

export function restoreWindowBounds(saved: unknown, workAreas: readonly Rect[]): WindowBounds | null {
    const normalized = normalizeWindowBounds(saved);
    if (normalized === null) {
        return null;
    }
    const clamped: WindowBounds = {
        x: normalized.x,
        y: normalized.y,
        width: Math.max(WINDOW_MIN_WIDTH, Math.round(normalized.width)),
        height: Math.max(WINDOW_MIN_HEIGHT, Math.round(normalized.height)),
    };
    if (!isBoundsVisible(clamped, workAreas)) {
        return null;
    }
    return clamped;
}

export function defaultWindowBounds(primaryWorkArea: Rect | null): WindowBounds {
    const width = WINDOW_DEFAULT_WIDTH;
    const height = WINDOW_DEFAULT_HEIGHT;
    if (primaryWorkArea === null) {
        return { x: 0, y: 0, width, height };
    }
    const usableWidth = Math.max(WINDOW_MIN_WIDTH, Math.min(width, primaryWorkArea.width));
    const usableHeight = Math.max(WINDOW_MIN_HEIGHT, Math.min(height, primaryWorkArea.height));
    return {
        x: Math.round(primaryWorkArea.x + Math.max(0, (primaryWorkArea.width - usableWidth) / 2)),
        y: Math.round(primaryWorkArea.y + Math.max(0, (primaryWorkArea.height - usableHeight) / 2)),
        width: usableWidth,
        height: usableHeight,
    };
}

export function chooseInitialBounds(
    saved: unknown,
    workAreas: readonly Rect[],
    primaryWorkArea: Rect | null,
): WindowBounds {
    const restored = restoreWindowBounds(saved, workAreas);
    if (restored !== null) {
        return restored;
    }
    return defaultWindowBounds(primaryWorkArea ?? workAreas[0] ?? null);
}
