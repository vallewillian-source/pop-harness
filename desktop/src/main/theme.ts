import { THEME_DARK_BACKGROUND, THEME_LIGHT_BACKGROUND } from "./constants.js";

export function themeBackgroundColor(dark: boolean): string {
    return dark ? THEME_DARK_BACKGROUND : THEME_LIGHT_BACKGROUND;
}
