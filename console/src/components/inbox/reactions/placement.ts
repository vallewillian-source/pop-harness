export type AnchorRectLike = {
    left: number;
    top: number;
    right: number;
    bottom: number;
};

export type SizeLike = {
    width: number;
    height: number;
};

export type ViewportLike = {
    width: number;
    height: number;
};

export type PopoverPlacement = {
    left: number;
    top: number;
    side: "above" | "below";
};

export type PopoverAlign = "start" | "end";

export const POPOVER_GUTTER = 8;
export const POPOVER_GAP = 8;

function clamp(value: number, min: number, max: number): number {
    return Math.min(Math.max(value, min), Math.max(min, max));
}

export function placeReactionBar(
    anchor: AnchorRectLike,
    size: SizeLike,
    viewport: ViewportLike,
    align: PopoverAlign,
    gutter: number = POPOVER_GUTTER,
    gap: number = POPOVER_GAP,
): PopoverPlacement {
    const width = Math.max(0, size.width);
    const height = Math.max(0, size.height);
    const maxLeft = Math.max(gutter, viewport.width - width - gutter);
    const idealLeft = align === "end" ? anchor.right - width : anchor.left;
    const left = clamp(idealLeft, gutter, maxLeft);

    const aboveTop = anchor.top - height - gap;
    const belowTop = anchor.bottom + gap;
    const side: "above" | "below" = aboveTop >= gutter ? "above" : "below";
    const maxTop = Math.max(gutter, viewport.height - height - gutter);
    const top = clamp(side === "above" ? aboveTop : belowTop, gutter, maxTop);
    return { left, top, side };
}
