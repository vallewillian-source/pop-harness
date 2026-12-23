export type Size = {
    width: number;
    height: number;
};

export type Point = {
    x: number;
    y: number;
};

export type ViewerTransform = {
    scale: number;
    translation: Point;
};

export const MIN_SCALE = 1;
export const MAX_SCALE = 5;
export const DOUBLE_TAP_SCALE = 2.5;
export const CLOSE_DRAG_THRESHOLD = 120;

const ZERO_POINT: Point = { x: 0, y: 0 };

export function clampScale(scale: number): number {
    if (!Number.isFinite(scale)) return MIN_SCALE;
    return Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));
}

export function fitImageSize(natural: Size, viewport: Size): Size {
    if (
        !Number.isFinite(natural.width) ||
        !Number.isFinite(natural.height) ||
        !Number.isFinite(viewport.width) ||
        !Number.isFinite(viewport.height) ||
        natural.width <= 0 ||
        natural.height <= 0 ||
        viewport.width <= 0 ||
        viewport.height <= 0
    ) {
        return { width: 0, height: 0 };
    }
    const scale = Math.min(viewport.width / natural.width, viewport.height / natural.height, 1);
    return { width: natural.width * scale, height: natural.height * scale };
}

export function maxTranslation(scale: number, viewport: Size, content: Size): Point {
    const boundedScale = clampScale(scale);
    const scaledWidth = Math.max(0, content.width * boundedScale);
    const scaledHeight = Math.max(0, content.height * boundedScale);
    return {
        x: Math.max(0, (scaledWidth - viewport.width) / 2),
        y: Math.max(0, (scaledHeight - viewport.height) / 2),
    };
}

export function clampTranslation(
    translation: Point,
    scale: number,
    viewport: Size,
    content: Size,
): Point {
    const bounds = maxTranslation(scale, viewport, content);
    const x = Number.isFinite(translation.x) ? translation.x : 0;
    const y = Number.isFinite(translation.y) ? translation.y : 0;
    const clamp = (value: number, bound: number): number => {
        const next = Math.min(bound, Math.max(-bound, value));
        return next === 0 ? 0 : next;
    };
    return {
        x: clamp(x, bounds.x),
        y: clamp(y, bounds.y),
    };
}

export type AnchoredZoomInput = {
    translation: Point;
    fromScale: number;
    toScale: number;
    focal: Point;
    viewport: Size;
    content: Size;
};

export function anchoredTranslation(input: AnchoredZoomInput): Point {
    const fromScale = clampScale(input.fromScale);
    const toScale = clampScale(input.toScale);
    const ratio = toScale / fromScale;
    const offsetX = input.focal.x - input.viewport.width / 2;
    const offsetY = input.focal.y - input.viewport.height / 2;
    const raw: Point = {
        x: input.translation.x * ratio + offsetX * (1 - ratio),
        y: input.translation.y * ratio + offsetY * (1 - ratio),
    };
    return clampTranslation(raw, toScale, input.viewport, input.content);
}

export type ZoomAtInput = {
    scale: number;
    translation: Point;
    nextScale: number;
    focal: Point;
    viewport: Size;
    content: Size;
};

export function zoomAt(input: ZoomAtInput): ViewerTransform {
    const scale = clampScale(input.nextScale);
    return {
        scale,
        translation: anchoredTranslation({
            translation: input.translation,
            fromScale: input.scale,
            toScale: scale,
            focal: input.focal,
            viewport: input.viewport,
            content: input.content,
        }),
    };
}

export type PinchTransformInput = {
    startScale: number;
    startTranslation: Point;
    eventScale: number;
    focal: Point;
    viewport: Size;
    content: Size;
};

export function pinchTransform(input: PinchTransformInput): ViewerTransform {
    const nextScale = clampScale(input.startScale * input.eventScale);
    return {
        scale: nextScale,
        translation: anchoredTranslation({
            translation: input.startTranslation,
            fromScale: input.startScale,
            toScale: nextScale,
            focal: input.focal,
            viewport: input.viewport,
            content: input.content,
        }),
    };
}

export type TouchCountState = {
    numberOfTouches: number;
    allTouches: readonly unknown[];
};

export function hasMultipleTouches(touches: TouchCountState): boolean {
    return touches.numberOfTouches > 1 || touches.allTouches.length > 1;
}

export type PinchStepInput = {
    scale: number;
    translation: Point;
    scaleChange: number;
    focal: Point;
    viewport: Size;
    content: Size;
};

export function pinchStepTransform(input: PinchStepInput): ViewerTransform {
    const scale = clampScale(input.scale);
    const translation = clampTranslation(
        input.translation,
        scale,
        input.viewport,
        input.content,
    );
    if (!Number.isFinite(input.scaleChange) || input.scaleChange <= 0) {
        return { scale, translation };
    }
    return zoomAt({
        scale,
        translation,
        nextScale: scale * input.scaleChange,
        focal: input.focal,
        viewport: input.viewport,
        content: input.content,
    });
}

export type DoubleTapInput = {
    scale: number;
    translation: Point;
    focal: Point;
    viewport: Size;
    content: Size;
};

export function doubleTapTransform(input: DoubleTapInput): ViewerTransform {
    if (input.scale > MIN_SCALE + 0.01) {
        return { scale: MIN_SCALE, translation: { ...ZERO_POINT } };
    }
    return zoomAt({
        scale: input.scale,
        translation: input.translation,
        nextScale: DOUBLE_TAP_SCALE,
        focal: input.focal,
        viewport: input.viewport,
        content: input.content,
    });
}

export type RotationResult = {
    fitted: Size;
    transform: ViewerTransform;
};

export function rotationTransform(natural: Size, viewport: Size): RotationResult {
    return {
        fitted: fitImageSize(natural, viewport),
        transform: { scale: MIN_SCALE, translation: { ...ZERO_POINT } },
    };
}

export function dragOffset(translationY: number): number {
    if (!Number.isFinite(translationY)) return 0;
    return Math.max(0, translationY);
}

export function shouldCloseFromDrag(dragY: number): boolean {
    return dragY >= CLOSE_DRAG_THRESHOLD;
}

export function centeredTransform(): ViewerTransform {
    return { scale: MIN_SCALE, translation: { ...ZERO_POINT } };
}
