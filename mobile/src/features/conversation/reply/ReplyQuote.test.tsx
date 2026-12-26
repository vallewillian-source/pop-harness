jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { MessageReply, ReplySummaryContext } from "@console/replies/types";
import {
    fictionalReplyPeople,
    replyFixturesC,
    replyFixturesL,
    type ReplyCFixture,
} from "@console/replies/fixtures";
import { replyDurationSuffix, replySummary } from "@console/replies/replySummary";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { storage } from "../../../platform/storage";
import {
    darkTokens,
    fontFamilies,
    lightTokens,
    THEME_STORAGE_KEY,
    ThemeProvider,
    type ThemeTokens,
} from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import {
    QUOTE_BAR_WIDTH,
    QUOTE_MIN_HEIGHT,
    QUOTE_MIN_WIDTH,
    QUOTE_PADDING_BOTTOM,
    QUOTE_PADDING_LEFT,
    QUOTE_PADDING_RIGHT,
    QUOTE_PADDING_TOP,
    QUOTE_RADIUS,
    QUOTE_STICKER_SIZE,
    QUOTE_THUMBNAIL_WIDTH,
    replyInkColor,
    ReplyQuote,
} from "./ReplyQuote";

const TOKEN_KEY_BY_COLOR_TOKEN: Record<string, keyof ThemeTokens> = {
    "--poph-reply-contact-ink": "pophReplyContactInk",
    "--pop-info-strong": "popInfoStrong",
    "--pop-identity-members": "popIdentityMembers",
    "--pop-success-text-card": "popSuccessTextCard",
    "--pop-text-muted-card": "popTextMutedCard",
};

const ICON_FRAGMENT: Record<string, string> = {
    image: "m21 15-4-4L6 21",
    video: "m16 10 6-3v10l-6-3",
    gif: "M9 10H7a1.6",
    sticker: "M15 3H6a3",
    voice: "M12 3.5a3 3 0 0 0-3 3v5",
    audio: "M9 18V5l11-2v13",
    document: "M14 3H7.5",
    lock: "M8 10V7",
    location: "M12 21s7-5.5",
    contact: "M4.5 20.5",
    poll: "M4 20V10",
    other: "M12 8v4.5",
};

function tokenValue(colorToken: string, tokens: ThemeTokens): string {
    return tokens[TOKEN_KEY_BY_COLOR_TOKEN[colorToken]];
}

function renderQuote(
    reply: MessageReply,
    options: {
        context?: ReplySummaryContext;
        locale?: "pt-BR" | "en-US";
        theme?: "dark" | "light";
        onPress?: () => void;
        lineClamp?: number;
    } = {},
) {
    const { context = {}, locale = "pt-BR", theme = "dark", onPress, lineClamp } = options;
    storage.setItem(THEME_STORAGE_KEY, theme);
    setLocale(locale);
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ReplyQuote
                    reply={reply}
                    currentMemberId={context.currentMemberId ?? null}
                    isOwnerPersonalLine={context.isOwnerPersonalLine ?? false}
                    lineClamp={lineClamp}
                    onPress={onPress}
                />
            </I18nProvider>
        </ThemeProvider>,
    );
}

function expectedLabel(reply: MessageReply, context: ReplySummaryContext, locale: "pt-BR" | "en-US"): string {
    const summary = replySummaryFor(reply, context, locale);
    setLocale(locale);
    if (summary.name === null || summary.name === "") {
        return translate("conversation.reply.quoteLabelNoName", {
            summary: summary.text,
        });
    }
    return translate("conversation.reply.quoteLabel", {
        name: summary.name,
        summary: summary.text,
    });
}

function replySummaryFor(
    reply: MessageReply,
    context: ReplySummaryContext,
    locale: "pt-BR" | "en-US",
) {
    return replySummary(reply, locale, context);
}

beforeEach(() => {
    setLocale("pt-BR");
    storage.removeItem(THEME_STORAGE_KEY);
});

afterEach(() => {
    storage.removeItem(THEME_STORAGE_KEY);
});

describe("ReplyQuote", () => {
    describe.each(["dark", "light"] as const)("quoted content C1 to C14 in the %s theme", (theme) => {
        for (const fixture of replyFixturesC) {
            it(`${fixture.rule} ${fixture.title}`, async () => {
                const tokens = (theme === "dark" ? darkTokens : lightTokens) as ThemeTokens;
                const onPress = jest.fn();
                await renderQuote(fixture.reply, {
                    context: fixture.context,
                    theme,
                    onPress,
                });
                const block = screen.getByTestId("reply-quote");
                const expected = fixture.expect;
                const ink = tokenValue(expected.colorToken, tokens);
                expect(block.props.accessibilityRole).toBe("button");
                expect(block.props.accessibilityLabel).toBe(
                    expectedLabel(fixture.reply, fixture.context ?? {}, "pt-BR"),
                );
                expect(flattenedStyle(block.props.style)).toMatchObject({
                    alignSelf: "stretch",
                    maxWidth: "100%",
                    minWidth: 176,
                    minHeight: 48,
                    flexDirection: "row",
                    alignItems: "stretch",
                    borderRadius: 8,
                    backgroundColor: tokens.popSurfaceCardTile,
                    overflow: "hidden",
                });
                const bar = screen.getByTestId("reply-quote-bar");
                expect(flattenedStyle(bar.props.style)).toEqual({
                    width: 3,
                    alignSelf: "stretch",
                    backgroundColor: ink,
                });
                expect(replyInkColor(expected, tokens)).toBe(ink);
                expect(flattenedStyle(screen.getByTestId("reply-quote-body").props.style)).toMatchObject({
                    paddingTop: 6,
                    paddingBottom: 6,
                    paddingLeft: 8,
                    paddingRight: 10,
                    gap: 1,
                });
                const nameNode = screen.queryByTestId("reply-quote-name");
                if (expected.name === null) {
                    expect(nameNode).toBeNull();
                } else {
                    expect(nameNode?.props.children).toBe(expected.name);
                    expect(nameNode?.props.numberOfLines).toBe(1);
                    expect(flattenedStyle(nameNode?.props.style)).toMatchObject({
                        fontFamily: fontFamilies.sansSemibold,
                        fontWeight: "600",
                        fontSize: 12,
                        lineHeight: 16,
                        color: ink,
                    });
                }
                const line = screen.getByTestId("reply-quote-line");
                const children = Array.isArray(line.props.children)
                    ? line.props.children
                    : [line.props.children];
                expect(children[0]).toBe(expected.text);
                expect(line.props.numberOfLines).toBe(
                    fixture.reply.kind === "text"
                        ? 3
                        : fixture.reply.kind === "document" &&
                            (fixture.reply.text === null || fixture.reply.text === "")
                          ? 1
                          : 2,
                );
                expect(flattenedStyle(line.props.style)).toMatchObject({
                    fontSize: 12,
                    lineHeight: 17,
                    color: expected.isUnavailable
                        ? tokens.popTextMutedCard
                        : tokens.popTextSecondary,
                    fontStyle: expected.isUnavailable ? "italic" : "normal",
                });
                const duration = screen.queryByTestId("reply-quote-duration");
                if (expected.duration === "") {
                    expect(duration).toBeNull();
                } else {
                    expect(duration?.props.children).toBe(
                        replyDurationSuffix({
                            text: expected.text,
                            label: expected.label,
                            duration: expected.duration,
                        }),
                    );
                    expect(flattenedStyle(duration?.props.style)).toMatchObject({
                        fontFamily: fontFamilies.monoRegular,
                        fontSize: 11,
                        lineHeight: 17,
                    });
                }
                const icon = screen.queryByTestId("reply-quote-icon");
                if (expected.icon === null) {
                    expect(icon).toBeNull();
                } else {
                    expect(icon).not.toBeNull();
                    expect(JSON.stringify(screen.toJSON())).toContain(ICON_FRAGMENT[expected.icon]);
                }
                const lineRow = screen.getByTestId("reply-quote-line-row");
                expect(flattenedStyle(lineRow.props.style)).toMatchObject({
                    flexDirection: "row",
                    alignItems: "flex-start",
                    gap: 4,
                });
                const thumbnail = screen.queryByTestId("reply-quote-thumbnail");
                if (fixture.reply.thumbnail === null) {
                    expect(thumbnail).toBeNull();
                } else {
                    expect(thumbnail).not.toBeNull();
                    expect(flattenedStyle(thumbnail?.props.style)).toMatchObject({
                        width: 48,
                        alignSelf: "stretch",
                        minHeight: 48,
                    });
                    const image = screen.getByTestId("reply-quote-thumbnail-image");
                    expect(image.props.source).toEqual({
                        uri: `data:${fixture.reply.thumbnail.mime};base64,${fixture.reply.thumbnail.data}`,
                    });
                    if (fixture.reply.kind === "sticker") {
                        expect(image.props.resizeMode).toBe("contain");
                        expect(flattenedStyle(image.props.style)).toMatchObject({
                            width: 36,
                            height: 36,
                        });
                    } else {
                        expect(image.props.resizeMode).toBe("cover");
                    }
                    if (fixture.reply.kind === "video") {
                        expect(screen.getByTestId("reply-quote-thumbnail-play")).toBeTruthy();
                    } else {
                        expect(screen.queryByTestId("reply-quote-thumbnail-play")).toBeNull();
                    }
                }
                fireEvent.press(block);
                expect(onPress).toHaveBeenCalledTimes(1);
            });
        }
    });

    it("keeps the quote measurements aligned with the specification", () => {
        setLocale("pt-BR");
        expect(QUOTE_MIN_WIDTH).toBe(176);
        expect(QUOTE_MIN_HEIGHT).toBe(48);
        expect(QUOTE_RADIUS).toBe(8);
        expect(QUOTE_BAR_WIDTH).toBe(3);
        expect(QUOTE_PADDING_TOP).toBe(6);
        expect(QUOTE_PADDING_BOTTOM).toBe(6);
        expect(QUOTE_PADDING_LEFT).toBe(8);
        expect(QUOTE_PADDING_RIGHT).toBe(10);
        expect(QUOTE_THUMBNAIL_WIDTH).toBe(48);
        expect(QUOTE_STICKER_SIZE).toBe(36);
    });

    it("never shows a voice transcription in the block", async () => {
        const fixture = replyFixturesC.find((entry) => entry.rule === "C7") as ReplyCFixture;
        const withTranscript = {
            ...fixture.reply,
            transcription_text: "Hidden transcript text",
            transcriptionText: "Hidden transcript text",
        } as unknown as MessageReply;
        await renderQuote(withTranscript);
        expect(screen.queryByText(/Hidden transcript text/)).toBeNull();
        const line = screen.getByTestId("reply-quote-line");
        const children = Array.isArray(line.props.children)
            ? line.props.children
            : [line.props.children];
        expect(children[0]).toBe(fixture.expect.text);
        expect(screen.getByTestId("reply-quote-duration").props.children).toBe(
            ` ${fixture.expect.duration}`,
        );
    });

    it("covers every author rule L1 to L10 with the shared fixtures", async () => {
        for (const fixture of replyFixturesL) {
            storage.setItem(THEME_STORAGE_KEY, "dark");
            setLocale("pt-BR");
            const view = await renderQuote(fixture.reply, {
                context: fixture.context,
                locale: "pt-BR",
                theme: "dark",
            });
            const ink = tokenValue(fixture.expectColorToken, darkTokens);
            expect(flattenedStyle(screen.getByTestId("reply-quote-bar").props.style).backgroundColor).toBe(ink);
            const nameNode = screen.queryByTestId("reply-quote-name");
            if (fixture.expectName === null) {
                expect(nameNode).toBeNull();
            } else {
                expect(nameNode?.props.children).toBe(fixture.expectName);
                expect(flattenedStyle(nameNode?.props.style).color).toBe(ink);
            }
            expect(screen.getByTestId("reply-quote").props.accessibilityLabel).toBe(
                expectedLabel(fixture.reply, fixture.context, "pt-BR"),
            );
            await view.unmount();
        }
    });

    it("uses the author ink token in the light theme too", async () => {
        for (const fixture of replyFixturesL) {
            storage.setItem(THEME_STORAGE_KEY, "light");
            setLocale("pt-BR");
            const view = await renderQuote(fixture.reply, {
                context: fixture.context,
                locale: "pt-BR",
                theme: "light",
            });
            const ink = tokenValue(fixture.expectColorToken, lightTokens as unknown as ThemeTokens);
            expect(flattenedStyle(screen.getByTestId("reply-quote-bar").props.style).backgroundColor).toBe(ink);
            const nameNode = screen.queryByTestId("reply-quote-name");
            if (fixture.expectName !== null) {
                expect(flattenedStyle(nameNode?.props.style).color).toBe(ink);
            }
            await view.unmount();
        }
    });

    it("renders shared fixture people without leaking an author name on C13", async () => {
        const fixture = replyFixturesC.find((entry) => entry.rule === "C13") as ReplyCFixture;
        expect(fictionalReplyPeople.contactName).not.toBe("");
        await renderQuote(fixture.reply, { locale: "pt-BR" });
        expect(screen.queryByTestId("reply-quote-name")).toBeNull();
        expect(screen.queryByTestId("reply-quote-icon")).toBeNull();
        expect(screen.getByTestId("reply-quote").props.accessibilityLabel).toBe(
            translate("conversation.reply.quoteLabelNoName", {
                summary: fixture.expect.text,
            }),
        );
    });

    it("honours a line clamp override for the banner", async () => {
        const fixture = replyFixturesC.find((entry) => entry.rule === "C2") as ReplyCFixture;
        await renderQuote(fixture.reply, { lineClamp: 2 });
        expect(screen.getByTestId("reply-quote-line").props.numberOfLines).toBe(2);
    });

    it("renders the English labels in en-US", async () => {
        const fixture = replyFixturesC.find((entry) => entry.rule === "C1") as ReplyCFixture;
        await renderQuote(fixture.reply, { locale: "en-US" });
        expect(screen.getByTestId("reply-quote").props.accessibilityLabel).toBe(
            translate("conversation.reply.quoteLabel", {
                name: fixture.expect.name ?? "",
                summary: fixture.expect.text,
            }),
        );
    });

    it("writes the duration without a dot for C4, C7 and C8 unless there is a caption", async () => {
        const fixtures = ["C4", "C7", "C8"].flatMap((rule) =>
            replyFixturesC.filter((entry) => entry.rule === rule),
        );
        expect(fixtures).toHaveLength(4);
        for (const fixture of fixtures) {
            const view = await renderQuote(fixture.reply, { locale: "pt-BR" });
            const duration = screen.getByTestId("reply-quote-duration");
            const hasCaption = fixture.expect.text !== fixture.expect.label;
            expect(duration.props.children).toBe(
                hasCaption ? ` · ${fixture.expect.duration}` : ` ${fixture.expect.duration}`,
            );
            await view.unmount();
        }
        const captionFixture = replyFixturesC.find(
            (entry) =>
                entry.rule === "C4" &&
                entry.reply.text !== null &&
                entry.expect.text !== entry.expect.label,
        );
        expect(captionFixture).toBeDefined();
        if (captionFixture !== undefined) {
            await renderQuote(captionFixture.reply, { locale: "pt-BR" });
            expect(screen.getByTestId("reply-quote-duration").props.children).toBe(" · 0:18");
        }
    });

    it("draws C8 audio with the musical note icon, not a waveform", async () => {
        const fixture = replyFixturesC.find((entry) => entry.rule === "C8") as ReplyCFixture;
        await renderQuote(fixture.reply, { locale: "pt-BR" });
        const tree = JSON.stringify(screen.toJSON());
        expect(screen.getByTestId("reply-quote-icon")).toBeTruthy();
        expect(tree).toContain(ICON_FRAGMENT.audio);
        expect(tree).not.toContain("M4 10v4");
    });
});
