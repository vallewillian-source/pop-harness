export type TextEdit = {
    value: string;
    caret: number;
};

const EMOJI_CLUSTER =
    /[\p{Extended_Pictographic}\u{1F1E6}-\u{1F1FF}\u20E3\uFE0E\uFE0F\u{1F3FB}-\u{1F3FF}]/u;

const MODIFIERS = new Set([
    0xfe0e,
    0xfe0f,
    0x20e3,
    0x1f3fb,
    0x1f3fc,
    0x1f3fd,
    0x1f3fe,
    0x1f3ff,
    0x200d,
]);

function isRegionalIndicator(point: number): boolean {
    return point >= 0x1f1e6 && point <= 0x1f1ff;
}

function fallbackPreviousClusterStart(value: string, caret: number): number {
    const points = Array.from(value.slice(0, caret));
    if (points.length === 0) return caret;
    let index = points.length - 1;
    const last = points[index]?.codePointAt(0) ?? 0;
    if (isRegionalIndicator(last) && index > 0) {
        const previous = points[index - 1]?.codePointAt(0) ?? 0;
        if (isRegionalIndicator(previous)) return caret - 4;
    }
    while (index > 0) {
        const point = points[index]?.codePointAt(0) ?? 0;
        const previous = points[index - 1]?.codePointAt(0) ?? 0;
        if (MODIFIERS.has(previous) || isRegionalIndicator(previous)) {
            index -= 1;
            continue;
        }
        if (MODIFIERS.has(point) || previous === 0x200d) {
            index -= 1;
            continue;
        }
        break;
    }
    if (index > 0 && points[index - 1]?.codePointAt(0) === 0x200d) {
        index -= 2;
    }
    return points.slice(0, index).join("").length;
}

export function previousClusterStart(value: string, caret: number): number {
    const slice = value.slice(0, caret);
    const segmenter = (Intl as unknown as {
        Segmenter?: new (
            locales?: string,
            options?: { granularity: "grapheme" },
        ) => { segment: (text: string) => Iterable<{ index: number }> };
    }).Segmenter;
    if (segmenter !== undefined) {
        let start = 0;
        for (const segment of new segmenter(undefined, { granularity: "grapheme" }).segment(slice)) {
            start = segment.index;
        }
        return start;
    }
    return fallbackPreviousClusterStart(value, caret);
}

export function insertAtCursor(
    value: string,
    start: number,
    end: number,
    inserted: string,
): TextEdit {
    const from = Math.max(0, Math.min(start, value.length));
    const to = Math.max(from, Math.min(end, value.length));
    const next = `${value.slice(0, from)}${inserted}${value.slice(to)}`;
    return { value: next, caret: from + inserted.length };
}

export function removeEmojiBackward(value: string, caret: number): TextEdit | null {
    if (caret <= 0) return null;
    const start = previousClusterStart(value, caret);
    if (start === caret) return null;
    const removed = value.slice(start, caret);
    if (!EMOJI_CLUSTER.test(removed)) return null;
    return {
        value: `${value.slice(0, start)}${value.slice(caret)}`,
        caret: start,
    };
}
