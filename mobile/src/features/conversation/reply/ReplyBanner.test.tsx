jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { AccessibilityInfo } from "react-native";
import type { ReplyTarget } from "@console/replies/types";
import { I18nProvider, setLocale } from "../../../i18n";
import { storage } from "../../../platform/storage";
import { darkTokens, lightTokens, THEME_STORAGE_KEY, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import {
    REPLY_BANNER_CANCEL_SIZE,
    REPLY_BANNER_MIN_HEIGHT,
    REPLY_BANNER_RADIUS,
    ReplyBanner,
    type ReplyBannerProps,
} from "./ReplyBanner";

function target(overrides: Partial<ReplyTarget> = {}): ReplyTarget {
    return {
        message_id: "msg_1",
        author: { kind: "contact", id: null, name: "Ana Paula Ribeiro", participant_number: null },
        kind: "text",
        text: "Tem em azul?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        ...overrides,
    };
}

function renderBanner(overrides: Partial<ReplyBannerProps> = {}) {
    const props: ReplyBannerProps = {
        reply: target(),
        onCancel: jest.fn(),
        ...overrides,
    };
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ReplyBanner {...props} />
            </I18nProvider>
        </ThemeProvider>,
    );
}

let announceSpy: jest.SpyInstance;

beforeEach(() => {
    setLocale("en-US");
    storage.removeItem(THEME_STORAGE_KEY);
    announceSpy = jest
        .spyOn(AccessibilityInfo, "announceForAccessibility")
        .mockImplementation(() => undefined);
});

afterEach(() => {
    announceSpy.mockRestore();
});

describe("ReplyBanner", () => {
    it("lays the full-width card surface above the bar with a 2-line quote and a 44 px cancel", async () => {
        const onCancel = jest.fn();
        await renderBanner({ onCancel });
        const banner = screen.getByTestId("reply-banner");
        expect(flattenedStyle(banner.props.style)).toMatchObject({
            alignSelf: "stretch",
            backgroundColor: darkTokens.popSurfaceCard,
            borderRadius: REPLY_BANNER_RADIUS,
            minHeight: REPLY_BANNER_MIN_HEIGHT,
        });
        expect(REPLY_BANNER_RADIUS).toBe(14);
        expect(positiveBorderWidths(banner.props.style)).toEqual([]);
        const quote = screen.getByTestId("reply-banner-quote");
        expect(quote).toBeTruthy();
        const line = screen.getByTestId("reply-banner-quote-line");
        expect(line.props.numberOfLines).toBe(2);
        const cancel = screen.getByTestId("reply-banner-cancel");
        expect(flattenedStyle(cancel.props.style)).toMatchObject({
            width: REPLY_BANNER_CANCEL_SIZE,
            height: REPLY_BANNER_CANCEL_SIZE,
        });
        expect(REPLY_BANNER_CANCEL_SIZE).toBe(44);
        expect(cancel.props.accessibilityLabel).toBe("Cancel reply");
        expect(positiveBorderWidths(cancel.props.style)).toEqual([]);
        await fireEvent.press(cancel);
        expect(onCancel).toHaveBeenCalledTimes(1);
    });

    it("announces the author being replied to when it opens", async () => {
        const view = await renderBanner();
        expect(announceSpy).toHaveBeenCalledWith("Replying to Ana Paula Ribeiro");
        expect(screen.getByTestId("reply-banner-announcement").props.children).toBeTruthy();
        expect(screen.getByText("Replying to Ana Paula Ribeiro")).toBeTruthy();
        await view.rerender(
            <ThemeProvider>
                <I18nProvider>
                    <ReplyBanner
                        reply={target({ message_id: "msg_2", author: { kind: "member", id: "user_me", name: "Marina", participant_number: null } })}
                        currentMemberId="user_me"
                        onCancel={jest.fn()}
                    />
                </I18nProvider>
            </ThemeProvider>,
        );
        expect(announceSpy).toHaveBeenLastCalledWith("Replying to You");
    });

    it("keeps the light card surface in the light theme", async () => {
        storage.setItem(THEME_STORAGE_KEY, "light");
        await renderBanner();
        const banner = screen.getByTestId("reply-banner");
        expect(flattenedStyle(banner.props.style).backgroundColor).toBe(
            lightTokens.popSurfaceCard,
        );
    });

    it("announces in Portuguese", async () => {
        setLocale("pt-BR");
        await renderBanner();
        expect(announceSpy).toHaveBeenCalledWith("Respondendo a Ana Paula Ribeiro");
        expect(screen.getByTestId("reply-banner-cancel").props.accessibilityLabel).toBe(
            "Cancelar resposta",
        );
    });
});
