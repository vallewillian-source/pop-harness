import { describe, expect, it } from "vitest";
import {
    MAX_ZOOM,
    MIN_ZOOM,
    activePageIndex,
    clampFractionRect,
    clampZoom,
    displayedPageSize,
    fractionToScreen,
    layoutPages,
    minFractionSize,
    normalizeFractionRect,
    normalizeRotation,
    rectFractionToScreen,
    rectScreenToFraction,
    resizeFractionRect,
    screenDeltaToFraction,
    screenToFraction,
    visiblePageRange,
    zoomedPageSize,
    type FractionRect,
    type Size,
} from "./geometry";

const PAGE: Size = { width: 595, height: 842 };
const ZOOMS = [MIN_ZOOM, 1, MAX_ZOOM];
const TEXT_MIN: Size = { width: 12, height: 10 };

function expectPoint(point: { x: number; y: number }, expected: { x: number; y: number }) {
    expect(point.x).toBeCloseTo(expected.x, 9);
    expect(point.y).toBeCloseTo(expected.y, 9);
}

function expectRect(rect: FractionRect, expected: FractionRect) {
    expect(rect.x).toBeCloseTo(expected.x, 9);
    expect(rect.y).toBeCloseTo(expected.y, 9);
    expect(rect.w).toBeCloseTo(expected.w, 9);
    expect(rect.h).toBeCloseTo(expected.h, 9);
}

describe("zoom", () => {
    it("clamps zoom between 50% and 300%", () => {
        expect(clampZoom(0.1)).toBe(0.5);
        expect(clampZoom(0.5)).toBe(0.5);
        expect(clampZoom(1)).toBe(1);
        expect(clampZoom(3)).toBe(3);
        expect(clampZoom(12)).toBe(3);
        expect(clampZoom(Number["NaN"])).toBe(1);
        expect(MIN_ZOOM).toBe(0.5);
        expect(MAX_ZOOM).toBe(3);
    });

    it("scales the displayed page size", () => {
        expect(zoomedPageSize(PAGE, 0.5)).toEqual({ width: 297.5, height: 421 });
        expect(zoomedPageSize(PAGE, 1)).toEqual({ width: 595, height: 842 });
        expect(zoomedPageSize(PAGE, 3)).toEqual({ width: 1785, height: 2526 });
        expect(zoomedPageSize(PAGE, 9)).toEqual(zoomedPageSize(PAGE, 3));
    });
});

describe("displayed page size", () => {
    it("uses the visible box and rotation", () => {
        const viewBox: [number, number, number, number] = [0, 0, 595, 842];
        expect(displayedPageSize({ viewBox })).toEqual({ width: 595, height: 842 });
        expect(displayedPageSize({ viewBox, rotation: 90 })).toEqual({
            width: 842,
            height: 595,
        });
        expect(displayedPageSize({ viewBox, rotation: 180 })).toEqual({
            width: 595,
            height: 842,
        });
        expect(displayedPageSize({ viewBox, rotation: 270 })).toEqual({
            width: 842,
            height: 595,
        });
        expect(displayedPageSize({ viewBox, rotation: -90 })).toEqual({
            width: 842,
            height: 595,
        });
        expect(displayedPageSize({ viewBox, rotation: 450 })).toEqual({
            width: 842,
            height: 595,
        });
    });

    it("handles a cropped box and the user unit", () => {
        expect(
            displayedPageSize({ viewBox: [10, 20, 310, 420] }),
        ).toEqual({ width: 300, height: 400 });
        expect(
            displayedPageSize({ viewBox: [0, 0, 300, 400], userUnit: 2 }),
        ).toEqual({ width: 600, height: 800 });
        expect(
            displayedPageSize({ viewBox: [0, 0, 300, 400], userUnit: 2, rotation: 90 }),
        ).toEqual({ width: 800, height: 600 });
    });

    it("normalizes rotation angles", () => {
        expect(normalizeRotation(0)).toBe(0);
        expect(normalizeRotation(90)).toBe(90);
        expect(normalizeRotation(180)).toBe(180);
        expect(normalizeRotation(270)).toBe(270);
        expect(normalizeRotation(-90)).toBe(270);
        expect(normalizeRotation(450)).toBe(90);
        expect(normalizeRotation(Number["NaN"])).toBe(0);
    });
});

describe("screen and fraction conversion", () => {
    it("keeps the same coordinates at 50%, 100% and 300%", () => {
        const fraction = { x: 0.25, y: 0.6 };
        for (const zoom of ZOOMS) {
            const screen = fractionToScreen(fraction, PAGE, zoom);
            expectPoint(screen, {
                x: 0.25 * PAGE.width * zoom,
                y: 0.6 * PAGE.height * zoom,
            });
            const back = screenToFraction(screen, PAGE, zoom);
            expectPoint(back, fraction);
        }
    });

    it("scales pixel deltas inversely with zoom", () => {
        const delta = { x: 30, y: 40 };
        const slow = screenDeltaToFraction(delta, PAGE, MIN_ZOOM);
        const fast = screenDeltaToFraction(delta, PAGE, MAX_ZOOM);
        expect(slow.x).toBeCloseTo(30 / (PAGE.width * MIN_ZOOM), 9);
        expect(slow.y).toBeCloseTo(40 / (PAGE.height * MIN_ZOOM), 9);
        expect(fast.x).toBeCloseTo(30 / (PAGE.width * MAX_ZOOM), 9);
        expect(fast.y).toBeCloseTo(40 / (PAGE.height * MAX_ZOOM), 9);
        expect(slow.x / fast.x).toBeCloseTo(MAX_ZOOM / MIN_ZOOM, 9);
    });

    it("converts rectangles proportionally for every zoom", () => {
        const rect: FractionRect = { x: 0.1, y: 0.2, w: 0.3, h: 0.15 };
        for (const zoom of ZOOMS) {
            const pixels = rectFractionToScreen(rect, PAGE, zoom);
            expect(pixels.x).toBeCloseTo(rect.x * PAGE.width * zoom, 9);
            expect(pixels.y).toBeCloseTo(rect.y * PAGE.height * zoom, 9);
            expect(pixels.w).toBeCloseTo(rect.w * PAGE.width * zoom, 9);
            expect(pixels.h).toBeCloseTo(rect.h * PAGE.height * zoom, 9);
            expectRect(rectScreenToFraction(pixels, PAGE, zoom), rect);
        }
    });

    it("keeps coordinates on a rotated page independent of zoom", () => {
        const rotated = displayedPageSize({
            viewBox: [0, 0, 595, 842],
            rotation: 90,
        });
        expect(rotated).toEqual({ width: 842, height: 595 });
        const fraction = { x: 0.25, y: 0.1 };
        const atOne = fractionToScreen(fraction, rotated, 1);
        expectPoint(atOne, { x: 210.5, y: 59.5 });
        for (const zoom of ZOOMS) {
            const screen = fractionToScreen(fraction, rotated, zoom);
            expectPoint(screen, { x: 210.5 * zoom, y: 59.5 * zoom });
            expectPoint(screenToFraction(screen, rotated, zoom), fraction);
        }
    });

    it("clamps screen points to the page edges", () => {
        expectPoint(screenToFraction({ x: -20, y: -5 }, PAGE, 1), { x: 0, y: 0 });
        expectPoint(screenToFraction({ x: PAGE.width + 50, y: PAGE.height + 10 }, PAGE, 1), {
            x: 1,
            y: 1,
        });
    });

    it("normalizes rectangles dragged in any direction", () => {
        const backwards: FractionRect = { x: 0.6, y: 0.5, w: -0.2, h: -0.1 };
        expectRect(normalizeFractionRect(backwards), {
            x: 0.4,
            y: 0.4,
            w: 0.2,
            h: 0.1,
        });
        const pixels = rectScreenToFraction({ x: 300, y: 200, w: -100, h: -50 }, PAGE, 1);
        expectRect(pixels, {
            x: 200 / PAGE.width,
            y: 150 / PAGE.height,
            w: 100 / PAGE.width,
            h: 50 / PAGE.height,
        });
    });
});

describe("rectangle bounds", () => {
    it("converts minimum points to fractions of the page", () => {
        const minimum = minFractionSize(TEXT_MIN, { width: 600, height: 800 });
        expect(minimum.width).toBeCloseTo(0.02, 9);
        expect(minimum.height).toBeCloseTo(0.0125, 9);
        const smaller = minFractionSize({ width: 1000, height: 100 }, { width: 100, height: 100 });
        expect(smaller).toEqual({ width: 1, height: 1 });
    });

    it("enforces the minimum area and stays inside the page", () => {
        const tiny: FractionRect = { x: 0.5, y: 0.5, w: 0.001, h: 0.001 };
        const grown = clampFractionRect(tiny, TEXT_MIN, { width: 600, height: 800 });
        expect(grown.w).toBeCloseTo(0.02, 9);
        expect(grown.h).toBeCloseTo(0.0125, 9);
        expect(grown.x).toBeCloseTo(0.5, 9);
        expect(grown.y).toBeCloseTo(0.5, 9);

        const overflow: FractionRect = { x: 0.95, y: 0.95, w: 0.3, h: 0.2 };
        const clamped = clampFractionRect(overflow, TEXT_MIN, PAGE);
        expect(clamped.x + clamped.w).toBeLessThanOrEqual(1);
        expect(clamped.y + clamped.h).toBeLessThanOrEqual(1);
        expect(clamped.x).toBeCloseTo(0.7, 9);
        expect(clamped.y).toBeCloseTo(0.8, 9);
        expect(clamped.w).toBeCloseTo(0.3, 9);
        expect(clamped.h).toBeCloseTo(0.2, 9);

        const negative: FractionRect = { x: -0.5, y: -0.25, w: 0.2, h: 0.2 };
        expectRect(clampFractionRect(negative, TEXT_MIN, PAGE), {
            x: 0,
            y: 0,
            w: 0.2,
            h: 0.2,
        });
    });
});

describe("resize handles", () => {
    const page: Size = { width: 600, height: 800 };
    const rect: FractionRect = { x: 0.2, y: 0.3, w: 0.3, h: 0.2 };

    it("moves each edge and corner from the opposite anchor", () => {
        expectRect(resizeFractionRect(rect, "e", { x: 0.7, y: 0.9 }, TEXT_MIN, page), {
            x: 0.2,
            y: 0.3,
            w: 0.5,
            h: 0.2,
        });
        expectRect(resizeFractionRect(rect, "w", { x: 0.1, y: 0.9 }, TEXT_MIN, page), {
            x: 0.1,
            y: 0.3,
            w: 0.4,
            h: 0.2,
        });
        expectRect(resizeFractionRect(rect, "s", { x: 0.1, y: 0.8 }, TEXT_MIN, page), {
            x: 0.2,
            y: 0.3,
            w: 0.3,
            h: 0.5,
        });
        expectRect(resizeFractionRect(rect, "n", { x: 0.1, y: 0.1 }, TEXT_MIN, page), {
            x: 0.2,
            y: 0.1,
            w: 0.3,
            h: 0.4,
        });
        expectRect(resizeFractionRect(rect, "nw", { x: 0.1, y: 0.2 }, TEXT_MIN, page), {
            x: 0.1,
            y: 0.2,
            w: 0.4,
            h: 0.3,
        });
        expectRect(resizeFractionRect(rect, "ne", { x: 0.6, y: 0.2 }, TEXT_MIN, page), {
            x: 0.2,
            y: 0.2,
            w: 0.4,
            h: 0.3,
        });
        expectRect(resizeFractionRect(rect, "sw", { x: 0.1, y: 0.8 }, TEXT_MIN, page), {
            x: 0.1,
            y: 0.3,
            w: 0.4,
            h: 0.5,
        });
        expectRect(resizeFractionRect(rect, "se", { x: 0.7, y: 0.8 }, TEXT_MIN, page), {
            x: 0.2,
            y: 0.3,
            w: 0.5,
            h: 0.5,
        });
    });

    it("stops at the page border", () => {
        const east = resizeFractionRect(rect, "e", { x: 1.5, y: 0.5 }, TEXT_MIN, page);
        expect(east.x + east.w).toBeCloseTo(1, 9);
        const west = resizeFractionRect(rect, "w", { x: -0.5, y: 0.5 }, TEXT_MIN, page);
        expect(west.x).toBe(0);
        const south = resizeFractionRect(rect, "s", { x: 0.5, y: 3 }, TEXT_MIN, page);
        expect(south.y + south.h).toBeCloseTo(1, 9);
        const north = resizeFractionRect(rect, "n", { x: 0.5, y: -3 }, TEXT_MIN, page);
        expect(north.y).toBe(0);
    });

    it("keeps the minimum area while resizing", () => {
        const minimum = { width: 12, height: 10 };
        const small = resizeFractionRect(rect, "e", { x: 0, y: 0.5 }, minimum, page);
        expect(small.w).toBeCloseTo(12 / page.width, 9);
        const shrinkNorth = resizeFractionRect(rect, "n", { x: 0.5, y: 0.9 }, minimum, page);
        expect(shrinkNorth.h).toBeCloseTo(10 / page.height, 9);
        const shrinkWest = resizeFractionRect(rect, "se", { x: 0.1, y: 0.1 }, minimum, page);
        expect(shrinkWest.x).toBeCloseTo(0.2, 9);
        expect(shrinkWest.y).toBeCloseTo(0.3, 9);
        expect(shrinkWest.w).toBeCloseTo(12 / page.width, 9);
        expect(shrinkWest.h).toBeCloseTo(10 / page.height, 9);
    });
});

describe("page layout", () => {
    it("stacks mixed page sizes with gaps and padding", () => {
        const layout = layoutPages(
            [PAGE, { width: 842, height: 595 }],
            1,
            10,
            20,
        );
        expect(layout.pages).toHaveLength(2);
        expect(layout.pages[0]).toEqual({
            index: 0,
            top: 20,
            width: 595,
            height: 842,
        });
        expect(layout.pages[1]).toEqual({
            index: 1,
            top: 872,
            width: 842,
            height: 595,
        });
        expect(layout.contentHeight).toBe(1487);
        expect(layout.contentWidth).toBe(882);
    });

    it("scales layout with zoom and handles an empty document", () => {
        const layout = layoutPages([PAGE], 0.5, 10, 20);
        expect(layout.pages[0]).toEqual({
            index: 0,
            top: 20,
            width: 297.5,
            height: 421,
        });
        expect(layout.contentHeight).toBe(461);
        expect(layoutPages([], 1, 10, 20)).toEqual({
            pages: [],
            contentWidth: 40,
            contentHeight: 40,
        });
    });
});

describe("visible page window", () => {
    const pages: Size[] = Array.from({ length: 10 }, () => ({ width: 1000, height: 1000 }));

    it("selects only pages near the viewport", () => {
        expect(visiblePageRange(pages, 1, 0, 700, 100, 0, 0)).toEqual({
            start: 0,
            end: 0,
        });
        expect(visiblePageRange(pages, 1, 1500, 700, 100, 0, 0)).toEqual({
            start: 1,
            end: 2,
        });
        expect(visiblePageRange(pages, 1, 8600, 700, 100, 0, 0)).toEqual({
            start: 8,
            end: 9,
        });
    });

    it("returns the nearest page when the window misses every page", () => {
        expect(visiblePageRange(pages, 1, 99999, 700, 100, 0, 0)).toEqual({
            start: 9,
            end: 9,
        });
        expect(visiblePageRange([], 1, 0, 700, 100, 0, 0)).toEqual({
            start: 0,
            end: -1,
        });
    });

    it("finds mixed pages at their vertical offsets", () => {
        const mixed = [PAGE, { width: 842, height: 595 }, PAGE];
        const range = visiblePageRange(mixed, 1, 1400, 200, 0, 10, 20);
        expect(range).toEqual({ start: 1, end: 2 });
    });
});

describe("active page", () => {
    const pages: Size[] = Array.from({ length: 3 }, () => ({ width: 1000, height: 1000 }));

    it("picks the page closest to the viewport center", () => {
        expect(activePageIndex(pages, 1, 0, 700, 0, 0)).toBe(0);
        expect(activePageIndex(pages, 1, 1500, 700, 0, 0)).toBe(1);
        expect(activePageIndex(pages, 1, 2500, 700, 0, 0)).toBe(2);
        expect(activePageIndex([], 1, 0, 700, 0, 0)).toBe(0);
    });
});
