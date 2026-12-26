import {
    IMAGE_ERROR_HEIGHT,
    IMAGE_MARGIN,
    IMAGE_RADIUS,
    cacheImageSize,
    clearImageSizeCache,
    dimensionsFromLoadEvent,
    fillImageLayout,
    getCachedImageSize,
    imageErrorLayout,
    imageLayout,
    maxImageWidth,
} from "./imageLayout";

beforeEach(() => {
    clearImageSizeCache();
});

describe("imageLayout", () => {
    it("fits landscape, portrait and square images within the bubble", () => {
        expect(imageLayout({ naturalWidth: 400, naturalHeight: 300 })).toEqual({
            width: 240,
            height: 180,
            resizeMode: "contain",
        });
        expect(imageLayout({ naturalWidth: 300, naturalHeight: 400 })).toEqual({
            width: 240,
            height: 320,
            resizeMode: "contain",
        });
        expect(imageLayout({ naturalWidth: 200, naturalHeight: 200 })).toEqual({
            width: 200,
            height: 200,
            resizeMode: "contain",
        });
        expect(imageLayout({ naturalWidth: 800, naturalHeight: 800 })).toEqual({
            width: 240,
            height: 240,
            resizeMode: "contain",
        });
    });

    it("center-crops extreme tall and wide images in the bubble", () => {
        expect(imageLayout({ naturalWidth: 100, naturalHeight: 1000 })).toEqual({
            width: 120,
            height: 320,
            resizeMode: "cover",
        });
        expect(imageLayout({ naturalWidth: 1000, naturalHeight: 100 })).toEqual({
            width: 240,
            height: 120,
            resizeMode: "cover",
        });
    });

    it("keeps small images natural with a minimum of 120", () => {
        expect(imageLayout({ naturalWidth: 40, naturalHeight: 40 })).toEqual({
            width: 120,
            height: 120,
            resizeMode: "contain",
        });
        expect(imageLayout({ naturalWidth: 40, naturalHeight: 30 })).toEqual({
            width: 160,
            height: 120,
            resizeMode: "contain",
        });
    });

    it("uses a 4:3 skeleton at the same maximum size without dimensions", () => {
        expect(imageLayout({})).toEqual({
            width: 240,
            height: 180,
            resizeMode: "contain",
        });
        expect(imageLayout({ innerWidth: 200 })).toEqual({
            width: 200,
            height: 150,
            resizeMode: "contain",
        });
        expect(imageLayout({ innerWidth: 300 })).toEqual({
            width: 240,
            height: 180,
            resizeMode: "contain",
        });
        expect(imageLayout({ naturalWidth: 0, naturalHeight: 0, innerWidth: 220 })).toEqual({
            width: 220,
            height: 165,
            resizeMode: "contain",
        });
    });

    it("respects inner widths from 200 to 300", () => {
        for (const innerWidth of [200, 220, 240, 260, 280, 300]) {
            const layout = imageLayout({
                naturalWidth: 400,
                naturalHeight: 300,
                innerWidth,
            });
            const expectedWidth = Math.min(240, innerWidth);
            expect(layout.width).toBe(expectedWidth);
            expect(layout.height).toBe(Math.round((expectedWidth * 3) / 4));
            expect(layout.height).toBeGreaterThanOrEqual(120);
            expect(layout.height).toBeLessThanOrEqual(320);
            expect(layout.width).toBeLessThanOrEqual(innerWidth);
            expect(layout.resizeMode).toBe("contain");
        }
        const portrait = imageLayout({
            naturalWidth: 300,
            naturalHeight: 400,
            innerWidth: 200,
        });
        expect(portrait).toEqual({ width: 200, height: 267, resizeMode: "contain" });
        const cappedPortrait = imageLayout({
            naturalWidth: 300,
            naturalHeight: 400,
            innerWidth: 280,
        });
        expect(cappedPortrait).toEqual({ width: 240, height: 320, resizeMode: "contain" });
    });

    it("crops extreme ratios inside narrower bubbles", () => {
        expect(
            imageLayout({ naturalWidth: 1000, naturalHeight: 100, innerWidth: 200 }),
        ).toEqual({ width: 200, height: 120, resizeMode: "cover" });
        expect(
            imageLayout({ naturalWidth: 100, naturalHeight: 1000, innerWidth: 200 }),
        ).toEqual({ width: 120, height: 320, resizeMode: "cover" });
    });

    it("fills a wider image bubble while keeping the aspect ratio and the height cap", () => {
        expect(
            fillImageLayout({ naturalWidth: 400, naturalHeight: 300, innerWidth: 292 }),
        ).toEqual({ width: 292, height: 219, resizeMode: "contain" });
        expect(
            fillImageLayout({ naturalWidth: 300, naturalHeight: 400, innerWidth: 292 }),
        ).toEqual({ width: 292, height: 320, resizeMode: "cover" });
        expect(
            fillImageLayout({ naturalWidth: 200, naturalHeight: 200, innerWidth: 222 }),
        ).toEqual({ width: 222, height: 222, resizeMode: "contain" });
        expect(fillImageLayout({ innerWidth: 292 })).toEqual({
            width: 292,
            height: 219,
            resizeMode: "contain",
        });
        expect(
            fillImageLayout({ naturalWidth: 1000, naturalHeight: 100, innerWidth: 292 }),
        ).toEqual({ width: 292, height: 120, resizeMode: "cover" });
    });

    it("exposes the fixed geometry values", () => {
        expect(IMAGE_RADIUS).toBe(10);
        expect(IMAGE_MARGIN).toBe(4);
        expect(IMAGE_ERROR_HEIGHT).toBe(120);
        expect(maxImageWidth(undefined)).toBe(240);
        expect(maxImageWidth(200)).toBe(200);
        expect(maxImageWidth(300)).toBe(240);
        expect(imageErrorLayout()).toEqual({ width: 240, height: 120 });
        expect(imageErrorLayout(200)).toEqual({ width: 200, height: 120 });
    });

    it("caches dimensions by attachment id", () => {
        expect(getCachedImageSize("att_1")).toBeNull();
        cacheImageSize("att_1", { width: 400, height: 300 });
        expect(getCachedImageSize("att_1")).toEqual({ width: 400, height: 300 });
        const copy = getCachedImageSize("att_1");
        if (copy !== null) copy.width = 1;
        expect(getCachedImageSize("att_1")).toEqual({ width: 400, height: 300 });
        cacheImageSize("att_1", { width: 0, height: 100 });
        cacheImageSize("", { width: 100, height: 100 });
        expect(getCachedImageSize("att_1")).toEqual({ width: 400, height: 300 });
        expect(getCachedImageSize("")).toBeNull();
        clearImageSizeCache();
        expect(getCachedImageSize("att_1")).toBeNull();
    });

    it("reads dimensions from native, web and test load events", () => {
        expect(
            dimensionsFromLoadEvent({
                nativeEvent: { source: { width: 400, height: 300 } },
            }),
        ).toEqual({ width: 400, height: 300 });
        expect(
            dimensionsFromLoadEvent({
                nativeEvent: { target: { naturalWidth: 96, naturalHeight: 64 } },
            }),
        ).toEqual({ width: 96, height: 64 });
        expect(dimensionsFromLoadEvent({ source: { width: 40, height: 40 } })).toEqual({
            width: 40,
            height: 40,
        });
        expect(
            dimensionsFromLoadEvent({
                currentTarget: { naturalWidth: 800, naturalHeight: 600 },
            }),
        ).toEqual({ width: 800, height: 600 });
        expect(dimensionsFromLoadEvent(null)).toBeNull();
        expect(dimensionsFromLoadEvent({ nativeEvent: {} })).toBeNull();
        expect(
            dimensionsFromLoadEvent({ nativeEvent: { source: { width: 0, height: 300 } } }),
        ).toBeNull();
    });
});
