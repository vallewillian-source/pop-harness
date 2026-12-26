import { controlBackground } from "../theme/plane";
import { darkTokens, lightTokens, type ThemeMode, type ThemeTokens } from "../theme/tokens";

type ColorTokens = Record<string, string>;

function channel(value: number): number {
    const normalized = value / 255;
    return normalized <= 0.04045 ? normalized / 12.92 : Math.pow((normalized + 0.055) / 1.055, 2.4);
}

function luminance(hex: string): number {
    const clean = hex.replace("#", "");
    const red = Number.parseInt(clean.slice(0, 2), 16);
    const green = Number.parseInt(clean.slice(2, 4), 16);
    const blue = Number.parseInt(clean.slice(4, 6), 16);
    return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue);
}

function contrast(foreground: string, background: string): number {
    const first = luminance(foreground);
    const second = luminance(background);
    const lighter = Math.max(first, second);
    const darker = Math.min(first, second);
    return (lighter + 0.05) / (darker + 0.05);
}

function token(tokens: ThemeTokens, name: string): string {
    return (tokens as unknown as ColorTokens)[name];
}

function controlFills(mode: ThemeMode): string[] {
    return [
        controlBackground("background", mode, "rest"),
        controlBackground("background", mode, "active"),
        controlBackground("card", mode, "rest"),
        controlBackground("card", mode, "active"),
    ];
}

function placeholderContrast(tokens: ThemeTokens, mode: ThemeMode): number {
    return Math.min(
        ...controlFills(mode).map((fill) => contrast(token(tokens, "pophTextMutedStrong"), fill)),
    );
}

const modes: Array<[ThemeMode, ThemeTokens]> = [
    ["dark", darkTokens],
    ["light", lightTokens as unknown as ThemeTokens],
];

describe("D5 contrast pairs", () => {
    it.each(modes)("keeps placeholder text readable on every control plane in %s", (mode, tokens) => {
        const ratio = placeholderContrast(tokens, mode);
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it.each(modes)("keeps the focused label readable on a card in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "pophAccentInk"), token(tokens, "popSurfaceCard"));
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it.each(modes)("keeps error text readable on the error field fill in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "popDanger"), token(tokens, "popDangerSoft"));
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it.each(modes)("keeps selection text readable on the selection fill in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "popWarnText"), token(tokens, "popAccentSoft"));
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it.each(modes)("keeps the empty selection mark visible on a card in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "pophLineReader"), token(tokens, "popSurfaceCard"));
        expect(ratio).toBeGreaterThanOrEqual(3);
    });

    it.each(modes)("keeps every reply author name readable on the quote tile in %s", (_mode, tokens) => {
        const tile = token(tokens, "popSurfaceCardTile");
        const authors = [
            "pophReplyContactInk",
            "popInfoStrong",
            "popIdentityMembers",
            "popSuccessTextCard",
            "popTextMutedCard",
        ];
        for (const author of authors) {
            expect(contrast(token(tokens, author), tile)).toBeGreaterThanOrEqual(4.5);
        }
    });

    it.each(modes)("keeps quoted text readable on the quote tile in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "popTextSecondary"), token(tokens, "popSurfaceCardTile"));
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it.each(modes)("keeps the hover quote name readable on the hover fill in %s", (_mode, tokens) => {
        const ratio = contrast(token(tokens, "popTextPrimary"), token(tokens, "popSurfaceHover"));
        expect(ratio).toBeGreaterThanOrEqual(4.5);
    });

    it("keeps the placeholder token above the retired muted token on dark control fills", () => {
        const worstFill = controlFills("dark").reduce((worst, fill) =>
            contrast(token(darkTokens, "pophTextMutedStrong"), fill) <
            contrast(token(darkTokens, "pophTextMutedStrong"), worst)
                ? fill
                : worst,
        );
        expect(contrast(token(darkTokens, "pophTextMutedStrong"), worstFill)).toBeGreaterThan(
            contrast(token(darkTokens, "popTextMuted"), worstFill),
        );
    });
});
