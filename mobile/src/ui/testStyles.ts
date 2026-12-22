import { StyleSheet } from "react-native";

const BORDER_WIDTH_KEYS = [
    "borderWidth",
    "borderTopWidth",
    "borderRightWidth",
    "borderBottomWidth",
    "borderLeftWidth",
    "borderStartWidth",
    "borderEndWidth",
] as const;

export function flattenedStyle(style: unknown): Record<string, unknown> {
    return StyleSheet.flatten(style as never) as Record<string, unknown>;
}

export function positiveBorderWidths(style: unknown): Array<[string, number]> {
    const flat = flattenedStyle(style);
    const entries: Array<[string, number]> = [];
    for (const key of BORDER_WIDTH_KEYS) {
        const value = flat[key];
        if (typeof value === "number" && value > 0) {
            entries.push([key, value]);
        }
    }
    return entries;
}

export function outlineWidth(style: unknown): number {
    const value = flattenedStyle(style).outlineWidth;
    return typeof value === "number" ? value : 0;
}
