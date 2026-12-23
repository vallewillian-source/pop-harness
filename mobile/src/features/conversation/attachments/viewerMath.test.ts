import {
    CLOSE_DRAG_THRESHOLD,
    DOUBLE_TAP_SCALE,
    MAX_SCALE,
    MIN_SCALE,
    anchoredTranslation,
    clampScale,
    clampTranslation,
    doubleTapTransform,
    dragOffset,
    fitImageSize,
    hasMultipleTouches,
    maxTranslation,
    pinchStepTransform,
    pinchTransform,
    rotationTransform,
    shouldCloseFromDrag,
    zoomAt,
} from "./viewerMath";

const VIEWPORT = { width: 390, height: 844 };
const NOT_A_NUMBER = Number("NaN");
const SQUARE = { width: 1000, height: 1000 };

describe("viewerMath", () => {
    it("fits the image inside the viewport", () => {
        expect(fitImageSize({ width: 4000, height: 3000 }, VIEWPORT)).toEqual({
            width: 390,
            height: 292.5,
        });
        expect(fitImageSize({ width: 300, height: 400 }, VIEWPORT)).toEqual({
            width: 300,
            height: 400,
        });
        expect(fitImageSize({ width: 390, height: 844 }, VIEWPORT)).toEqual({
            width: 390,
            height: 844,
        });
        expect(fitImageSize({ width: 0, height: 100 }, VIEWPORT)).toEqual({
            width: 0,
            height: 0,
        });
    });

    it("computes translation bounds at 1x, 2.5x and 5x", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        expect(fitted).toEqual({ width: 390, height: 390 });
        expect(maxTranslation(1, VIEWPORT, fitted)).toEqual({ x: 0, y: 0 });
        expect(maxTranslation(2.5, VIEWPORT, fitted)).toEqual({ x: 292.5, y: 65.5 });
        expect(maxTranslation(5, VIEWPORT, fitted)).toEqual({ x: 780, y: 553 });
        expect(maxTranslation(0.5, VIEWPORT, fitted)).toEqual({ x: 0, y: 0 });
        expect(maxTranslation(9, VIEWPORT, fitted)).toEqual({ x: 780, y: 553 });
    });

    it("clamps translation to the current bounds", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        expect(clampTranslation({ x: 9999, y: -9999 }, 2.5, VIEWPORT, fitted)).toEqual({
            x: 292.5,
            y: -65.5,
        });
        expect(clampTranslation({ x: -9999, y: 9999 }, 1, VIEWPORT, fitted)).toEqual({
            x: 0,
            y: 0,
        });
        expect(clampTranslation({ x: NOT_A_NUMBER, y: 20 }, 5, VIEWPORT, fitted)).toEqual({
            x: 0,
            y: 20,
        });
    });

    it("keeps the focal point fixed while zooming", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const focal = { x: 300, y: 422 };
        const translation = anchoredTranslation({
            translation: { x: 0, y: 0 },
            fromScale: 1,
            toScale: 2.5,
            focal,
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(translation.x).toBeCloseTo(-157.5, 6);
        expect(translation.y).toBeCloseTo(0, 6);
        const offsetX = focal.x - VIEWPORT.width / 2;
        const offsetY = focal.y - VIEWPORT.height / 2;
        const contentX = (offsetX - 0) / 1;
        const contentY = (offsetY - 0) / 1;
        expect(contentX * 2.5 + translation.x).toBeCloseTo(offsetX, 6);
        expect(contentY * 2.5 + translation.y).toBeCloseTo(offsetY, 6);
    });

    it("clamps anchored zoom to the image edges", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const translation = anchoredTranslation({
            translation: { x: 0, y: 0 },
            fromScale: 1,
            toScale: 5,
            focal: { x: 390, y: 844 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(translation).toEqual({ x: -780, y: -553 });
        const inverse = anchoredTranslation({
            translation,
            fromScale: 5,
            toScale: 1,
            focal: { x: 195, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(inverse).toEqual({ x: 0, y: 0 });
    });

    it("zooms at a point and clamps the scale between 1x and 5x", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const zoomed = zoomAt({
            scale: 1,
            translation: { x: 0, y: 0 },
            nextScale: 2.5,
            focal: { x: 300, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(zoomed.scale).toBe(2.5);
        expect(zoomed.translation.x).toBeCloseTo(-157.5, 6);
        expect(clampScale(0.2)).toBe(MIN_SCALE);
        expect(clampScale(99)).toBe(MAX_SCALE);
        expect(clampScale(NOT_A_NUMBER)).toBe(MIN_SCALE);
        expect(zoomAt({
            scale: 1,
            translation: { x: 0, y: 0 },
            nextScale: 10,
            focal: { x: 195, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        }).scale).toBe(5);
    });

    it("follows the fingers during a pinch around the focal point", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const centered = pinchTransform({
            startScale: 1,
            startTranslation: { x: 0, y: 0 },
            eventScale: 2,
            focal: { x: 195, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(centered.scale).toBe(2);
        expect(centered.translation).toEqual({ x: 0, y: 0 });

        const offCenter = pinchTransform({
            startScale: 1,
            startTranslation: { x: 0, y: 0 },
            eventScale: 2,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(offCenter.scale).toBe(2);
        expect(offCenter.translation.x).toBeCloseTo(-100, 6);
        expect(offCenter.translation.y).toBeCloseTo(0, 6);

        const continued = pinchTransform({
            startScale: 1,
            startTranslation: { x: 0, y: 0 },
            eventScale: 8,
            focal: { x: 195, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(continued.scale).toBe(5);
    });

    it("accumulates incremental pinch scaleChanges around the current focal point", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const first = pinchStepTransform({
            scale: 1,
            translation: { x: 0, y: 0 },
            scaleChange: 1.5,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(first.scale).toBe(1.5);
        expect(first.translation.x).toBeCloseTo(-50, 6);
        const second = pinchStepTransform({
            scale: first.scale,
            translation: first.translation,
            scaleChange: 2,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(second.scale).toBe(3);
        const direct = pinchTransform({
            startScale: 1,
            startTranslation: { x: 0, y: 0 },
            eventScale: 3,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(second.scale).toBe(direct.scale);
        expect(second.translation.x).toBeCloseTo(direct.translation.x, 6);
        expect(second.translation.y).toBeCloseTo(direct.translation.y, 6);
    });

    it("keeps the transform still when a pointer lifts with an unchanged scale", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const zoomed = pinchTransform({
            startScale: 1,
            startTranslation: { x: 0, y: 0 },
            eventScale: 2,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        const lifted = pinchStepTransform({
            scale: zoomed.scale,
            translation: zoomed.translation,
            scaleChange: 1,
            focal: { x: 380, y: 800 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(lifted).toEqual(zoomed);
    });

    it("clamps incremental pinch at 5x without drifting the translation", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const clamped = pinchStepTransform({
            scale: 4,
            translation: { x: 0, y: 0 },
            scaleChange: 3,
            focal: { x: 295, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(clamped.scale).toBe(MAX_SCALE);
        const extra = pinchStepTransform({
            scale: clamped.scale,
            translation: clamped.translation,
            scaleChange: 2,
            focal: { x: 30, y: 30 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(extra).toEqual(clamped);
    });

    it("ignores invalid incremental scale changes", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const base = {
            scale: 2,
            translation: { x: 10, y: 0 },
            focal: { x: 300, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        };
        const invalid = [{ scaleChange: 0 }, { scaleChange: NOT_A_NUMBER }, { scaleChange: -1 }];
        for (const change of invalid) {
            expect(pinchStepTransform({ ...base, ...change })).toEqual({
                scale: 2,
                translation: { x: 10, y: 0 },
            });
        }
    });

    it("detects multi-touch taps from pointer counts and pointer lists", () => {
        expect(hasMultipleTouches({ numberOfTouches: 1, allTouches: [{}] })).toBe(false);
        expect(hasMultipleTouches({ numberOfTouches: 2, allTouches: [{}] })).toBe(true);
        expect(hasMultipleTouches({ numberOfTouches: 1, allTouches: [{}, {}] })).toBe(true);
        expect(hasMultipleTouches({ numberOfTouches: 0, allTouches: [] })).toBe(false);
    });

    it("toggles double tap between 1x and 2.5x at the tapped point", () => {
        const fitted = fitImageSize(SQUARE, VIEWPORT);
        const zoomed = doubleTapTransform({
            scale: 1,
            translation: { x: 0, y: 0 },
            focal: { x: 300, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(zoomed.scale).toBe(DOUBLE_TAP_SCALE);
        expect(zoomed.translation.x).toBeCloseTo(-157.5, 6);
        const reset = doubleTapTransform({
            scale: zoomed.scale,
            translation: zoomed.translation,
            focal: { x: 300, y: 422 },
            viewport: VIEWPORT,
            content: fitted,
        });
        expect(reset).toEqual({ scale: 1, translation: { x: 0, y: 0 } });
    });

    it("recenters at 1x after a rotation", () => {
        const natural = { width: 4000, height: 3000 };
        const portrait = rotationTransform(natural, { width: 390, height: 844 });
        expect(portrait.fitted).toEqual({ width: 390, height: 292.5 });
        expect(portrait.transform).toEqual({ scale: 1, translation: { x: 0, y: 0 } });
        const landscape = rotationTransform(natural, { width: 844, height: 390 });
        expect(landscape.fitted).toEqual({ width: 520, height: 390 });
        expect(landscape.transform).toEqual({ scale: 1, translation: { x: 0, y: 0 } });
    });

    it("tracks downward drag and the close threshold", () => {
        expect(dragOffset(-20)).toBe(0);
        expect(dragOffset(30)).toBe(30);
        expect(dragOffset(NOT_A_NUMBER)).toBe(0);
        expect(shouldCloseFromDrag(CLOSE_DRAG_THRESHOLD - 1)).toBe(false);
        expect(shouldCloseFromDrag(CLOSE_DRAG_THRESHOLD)).toBe(true);
    });
});
