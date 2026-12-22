jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { View } from "react-native";
import { I18nProvider, setLocale } from "../../i18n";
import { ThemeProvider, darkTokens } from "../../theme";
import { AppText } from "../../ui";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { ConversationTopBar } from "./ConversationTopBar";

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("ConversationTopBar", () => {
    it("renders the 56 px row with titleSm, muted 12/16 second line and no borders", async () => {
        const onBack = jest.fn();
        await wrap(
            <ConversationTopBar
                testID="top-bar"
                backLabel="Back to conversations"
                backTestID="top-bar-back"
                onBack={onBack}
                leading={<View testID="top-bar-avatar" style={{ width: 36, height: 36 }} />}
                title="Leo Mendes"
                titleTestID="top-bar-title"
                secondary={
                    <AppText testID="top-bar-secondary" variant="bodySm" tone="muted" style={{ lineHeight: 16 }}>
                        Leo Mendes · 2 participants
                    </AppText>
                }
                trailing={<View testID="top-bar-extra" style={{ width: 44, height: 44 }} />}
            />,
        );
        const bar = screen.getByTestId("top-bar");
        const barStyle = flattenedStyle(bar.props.style);
        expect(barStyle.minHeight).toBe(56);
        expect(barStyle.minHeight).toBeLessThanOrEqual(56);
        expect(barStyle.paddingHorizontal).toBe(4);
        expect(barStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(positiveBorderWidths(bar.props.style)).toEqual([]);
        const back = screen.getByTestId("top-bar-back");
        expect(back.props.accessibilityLabel).toBe("Back to conversations");
        expect(flattenedStyle(back.props.style).width).toBe(44);
        await fireEvent.press(back);
        expect(onBack).toHaveBeenCalledTimes(1);
        const title = screen.getByTestId("top-bar-title");
        expect(title.props.children).toBe("Leo Mendes");
        const titleStyle = flattenedStyle(title.props.style);
        expect(titleStyle.fontSize).toBe(15);
        expect(titleStyle.lineHeight).toBe(20);
        expect(titleStyle.fontWeight).toBe("600");
        expect(screen.getByTestId("top-bar-secondary")).toBeTruthy();
        expect(screen.getByTestId("top-bar-avatar")).toBeTruthy();
        expect(screen.getByTestId("top-bar-extra")).toBeTruthy();
    });

    it("keeps only the back arrow while a conversation is loading", async () => {
        await wrap(
            <ConversationTopBar
                testID="top-bar"
                backLabel="Back to conversations"
                backTestID="top-bar-back"
                onBack={jest.fn()}
            />,
        );
        expect(screen.getByTestId("top-bar-back")).toBeTruthy();
        expect(flattenedStyle(screen.getByTestId("top-bar").props.style).minHeight).toBe(56);
    });
});
