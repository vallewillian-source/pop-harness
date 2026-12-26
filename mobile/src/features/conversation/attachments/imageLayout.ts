export type ImageDimensions = {
    width: number;
    height: number;
};

export type ImageResizeMode = "contain" | "cover";

export type ImageLayout = {
    width: number;
    height: number;
    resizeMode: ImageResizeMode;
};

export type ImageErrorLayout = {
    width: number;
    height: number;
};

export type ImageLayoutInput = {
    naturalWidth?: number | null;
    naturalHeight?: number | null;
    innerWidth?: number | null;
};

export const IMAGE_MAX_WIDTH = 240;
export const IMAGE_MIN_WIDTH = 120;
export const IMAGE_MIN_HEIGHT = 120;
export const IMAGE_MAX_HEIGHT = 320;
export const IMAGE_ERROR_HEIGHT = 120;
export const IMAGE_RADIUS = 10;
export const IMAGE_MARGIN = 4;
export const IMAGE_GAP = 4;
export const IMAGE_SKELETON_RATIO = 4 / 3;

const sizeCache = new Map<string, ImageDimensions>();

function positiveNumber(value: number | null | undefined): number | null {
    return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

export function maxImageWidth(innerWidth?: number | null): number {
    const inner = positiveNumber(innerWidth);
    if (inner === null) return IMAGE_MAX_WIDTH;
    return Math.max(1, Math.floor(Math.min(IMAGE_MAX_WIDTH, inner)));
}

export function imageLayout({
    naturalWidth,
    naturalHeight,
    innerWidth,
}: ImageLayoutInput): ImageLayout {
    const maxWidth = maxImageWidth(innerWidth);
    const minWidth = Math.min(IMAGE_MIN_WIDTH, maxWidth);
    const widthLimit = positiveNumber(naturalWidth);
    const heightLimit = positiveNumber(naturalHeight);
    if (widthLimit === null || heightLimit === null) {
        const height = Math.min(
            IMAGE_MAX_HEIGHT,
            Math.max(IMAGE_MIN_HEIGHT, Math.round(maxWidth / IMAGE_SKELETON_RATIO)),
        );
        return { width: maxWidth, height, resizeMode: "contain" };
    }
    const ratio = widthLimit / heightLimit;
    let width = widthLimit;
    let height = heightLimit;
    if (width < minWidth || height < IMAGE_MIN_HEIGHT) {
        const scale = Math.max(minWidth / width, IMAGE_MIN_HEIGHT / height, 1);
        width *= scale;
        height *= scale;
    }
    if (width > maxWidth) {
        const scale = maxWidth / width;
        width = maxWidth;
        height *= scale;
    }
    if (height > IMAGE_MAX_HEIGHT) {
        const scale = IMAGE_MAX_HEIGHT / height;
        height = IMAGE_MAX_HEIGHT;
        width *= scale;
    }
    let resizeMode: ImageResizeMode = "contain";
    if (width < minWidth) {
        width = minWidth;
        resizeMode = "cover";
    }
    if (height < IMAGE_MIN_HEIGHT) {
        height = IMAGE_MIN_HEIGHT;
        resizeMode = "cover";
    }
    if (width > maxWidth) {
        width = maxWidth;
        resizeMode = "cover";
    }
    if (height > IMAGE_MAX_HEIGHT) {
        height = IMAGE_MAX_HEIGHT;
        resizeMode = "cover";
    }
    const roundedWidth = Math.min(maxWidth, Math.max(1, Math.round(width)));
    const roundedHeight = Math.min(IMAGE_MAX_HEIGHT, Math.max(1, Math.round(height)));
    if (Math.abs(roundedWidth / roundedHeight - ratio) > 0.01) resizeMode = "cover";
    return { width: roundedWidth, height: roundedHeight, resizeMode };
}

export function fillImageLayout({
    naturalWidth,
    naturalHeight,
    innerWidth,
}: ImageLayoutInput): ImageLayout {
    const widthValue = positiveNumber(innerWidth);
    if (widthValue === null) return imageLayout({ naturalWidth, naturalHeight });
    const width = Math.max(1, Math.round(widthValue));
    const widthLimit = positiveNumber(naturalWidth);
    const heightLimit = positiveNumber(naturalHeight);
    if (widthLimit === null || heightLimit === null) {
        const height = Math.min(
            IMAGE_MAX_HEIGHT,
            Math.max(IMAGE_MIN_HEIGHT, Math.round(width / IMAGE_SKELETON_RATIO)),
        );
        return { width, height, resizeMode: "contain" };
    }
    const ratio = widthLimit / heightLimit;
    let height = width / ratio;
    let resizeMode: ImageResizeMode = "contain";
    if (height > IMAGE_MAX_HEIGHT) {
        height = IMAGE_MAX_HEIGHT;
        resizeMode = "cover";
    }
    if (height < IMAGE_MIN_HEIGHT) {
        height = IMAGE_MIN_HEIGHT;
        resizeMode = "cover";
    }
    const roundedHeight = Math.max(1, Math.round(height));
    if (Math.abs(width / roundedHeight - ratio) > 0.01) resizeMode = "cover";
    return { width, height: roundedHeight, resizeMode };
}

export function imageErrorLayout(innerWidth?: number | null): ImageErrorLayout {
    return { width: maxImageWidth(innerWidth), height: IMAGE_ERROR_HEIGHT };
}

export function getCachedImageSize(id: string): ImageDimensions | null {
    const entry = sizeCache.get(id);
    return entry === undefined ? null : { width: entry.width, height: entry.height };
}

export function cacheImageSize(id: string, dimensions: ImageDimensions): void {
    const width = positiveNumber(dimensions.width);
    const height = positiveNumber(dimensions.height);
    if (id === "" || width === null || height === null) return;
    sizeCache.set(id, { width, height });
}

export function clearImageSizeCache(): void {
    sizeCache.clear();
}

type UnknownRecord = Record<string, unknown>;

function recordOf(value: unknown): UnknownRecord | null {
    return typeof value === "object" && value !== null ? (value as UnknownRecord) : null;
}

function dimensionsOf(value: unknown): ImageDimensions | null {
    const record = recordOf(value);
    if (record === null) return null;
    const width =
        positiveNumber(record.width as number | null | undefined) ??
        positiveNumber(record.naturalWidth as number | null | undefined);
    const height =
        positiveNumber(record.height as number | null | undefined) ??
        positiveNumber(record.naturalHeight as number | null | undefined);
    if (width === null || height === null) return null;
    return { width, height };
}

export function dimensionsFromLoadEvent(event: unknown): ImageDimensions | null {
    const record = recordOf(event);
    if (record === null) return null;
    const native = recordOf(record.nativeEvent);
    const candidates: unknown[] = [
        native?.source,
        native?.target,
        native,
        record.source,
        record.target,
        record.currentTarget,
    ];
    for (const candidate of candidates) {
        const dimensions = dimensionsOf(candidate);
        if (dimensions !== null) return dimensions;
    }
    return null;
}
