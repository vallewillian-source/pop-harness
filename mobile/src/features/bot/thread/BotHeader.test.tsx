jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { BotHeader } from "./BotHeader";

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

describe("BotHeader", () => {
    it("matches the 56 px conversation header with titleSm, muted second line and the new-conversation action", async () => {
        const onBack = jest.fn();
        const onNew = jest.fn();
        await wrap(<BotHeader onBack={onBack} onNew={onNew} newTestID="bot-thread-new" />);
        const header = screen.getByTestId("bot-header");
        const headerStyle = flattenedStyle(header.props.style);
        expect(headerStyle.minHeight).toBe(56);
        expect(headerStyle.paddingHorizontal).toBe(4);
        expect(headerStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(positiveBorderWidths(header.props.style)).toEqual([]);
        const title = screen.getByTestId("bot-thread-title");
        expect(title.props.children).toBe(translate("assistant.headerTitle"));
        const titleStyle = flattenedStyle(title.props.style);
        expect(titleStyle.fontSize).toBe(15);
        expect(titleStyle.lineHeight).toBe(20);
        expect(flattenedStyle(screen.getByTestId("bot-header-subtitle").props.style).lineHeight).toBe(
            16,
        );
        const back = screen.getByTestId("bot-back");
        expect(back.props.accessibilityLabel).toBe("History");
        expect(flattenedStyle(back.props.style).width).toBe(44);
        await fireEvent.press(back);
        expect(onBack).toHaveBeenCalledTimes(1);
        const plus = screen.getByTestId("bot-thread-new");
        expect(plus.props.accessibilityLabel).toBe("New conversation");
        expect(flattenedStyle(plus.props.style).width).toBe(44);
        await fireEvent.press(plus);
        expect(onNew).toHaveBeenCalledTimes(1);
    });

    it("keeps the back arrow without the new-conversation action when disabled", async () => {
        await wrap(<BotHeader onBack={jest.fn()} />);
        expect(screen.getByTestId("bot-back")).toBeTruthy();
        expect(screen.queryByTestId("bot-thread-new")).toBeNull();
        expect(screen.getByTestId("bot-thread-title").props.children).toBe(
            translate("assistant.headerTitle"),
        );
    });
});
