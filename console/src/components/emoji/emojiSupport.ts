const cache = new Map<string, boolean>();
let canvasUnavailable = false;

const FONT =
    '24px "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", "Twemoji Mozilla", sans-serif';

function draw(context: CanvasRenderingContext2D, text: string): Uint8ClampedArray | null {
    context.clearRect(0, 0, 32, 32);
    context.fillStyle = "#000";
    context.textBaseline = "top";
    context.fillText(text, 0, 0);
    try {
        return context.getImageData(0, 0, 32, 32).data;
    } catch {
        return null;
    }
}

export function isEmojiSupported(unicode: string): boolean {
    const known = cache.get(unicode);
    if (known !== undefined) return known;
    if (canvasUnavailable) return true;
    try {
        const canvas = document.createElement("canvas");
        canvas.width = 32;
        canvas.height = 32;
        const context = canvas.getContext("2d", { willReadFrequently: true });
        if (context === null) {
            canvasUnavailable = true;
            cache.set(unicode, true);
            return true;
        }
        context.font = FONT;
        const rendered = draw(context, unicode);
        const missing = draw(context, "\u{10FFFF}");
        if (rendered === null || missing === null) {
            cache.set(unicode, true);
            return true;
        }
        let painted = false;
        let differs = false;
        for (let index = 0; index < rendered.length; index += 1) {
            if (rendered[index] !== 0) painted = true;
            if (rendered[index] !== missing[index]) differs = true;
        }
        const supported = painted && differs;
        cache.set(unicode, supported);
        return supported;
    } catch {
        canvasUnavailable = true;
        cache.set(unicode, true);
        return true;
    }
}

export function filterSupported<T extends { unicode: string }>(items: T[]): T[] {
    return items.filter((item) => isEmojiSupported(item.unicode));
}
