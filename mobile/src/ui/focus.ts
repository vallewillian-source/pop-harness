import type { ThemeTokens } from "../theme";

export const FOCUS_RING_WIDTH = 2;

export function focusBorder(focused: boolean, tokens: ThemeTokens) {
    return {
        borderWidth: FOCUS_RING_WIDTH,
        borderColor: focused ? tokens.pophAccentInk : "transparent",
    };
}
