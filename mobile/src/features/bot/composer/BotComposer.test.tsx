jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { MESSAGE_BAR_RESTING_HEIGHT } from "../../messaging";
import { BotComposer } from "./BotComposer";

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

describe("BotComposer", () => {
    it("rests at 56 with a 44 field and accessible composer label", async () => {
        await wrap(
            <BotComposer
                value=""
                streaming={false}
                onChangeText={jest.fn()}
                onSend={jest.fn()}
                onStop={jest.fn()}
            />,
        );
        const bar = screen.getByTestId("bot-thread");
        const barStyle = flattenedStyle(bar.props.style);
        expect(barStyle.minHeight).toBe(MESSAGE_BAR_RESTING_HEIGHT);
        expect(barStyle.minHeight).toBeLessThanOrEqual(56);
        expect(barStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(flattenedStyle(screen.getByTestId("bot-thread-field").props.style).height).toBe(44);
        expect(screen.getByTestId("bot-composer-input").props.accessibilityLabel).toBe(
            translate("assistant.composerLabel"),
        );
        expect(screen.getByTestId("bot-thread-emoji")).toBeTruthy();
    });

    it("keeps send disabled while the draft is empty", async () => {
        const onSend = jest.fn();
        const onStop = jest.fn();
        await wrap(
            <BotComposer
                value="   "
                streaming={false}
                onChangeText={jest.fn()}
                onSend={onSend}
                onStop={onStop}
            />,
        );
        expect(screen.getByTestId("bot-send").props.accessibilityState).toMatchObject({
            disabled: true,
        });
        await fireEvent.press(screen.getByTestId("bot-send"));
        expect(onSend).not.toHaveBeenCalled();
        expect(onStop).not.toHaveBeenCalled();
    });

    it("sends the trimmed text and reports draft changes", async () => {
        const onSend = jest.fn();
        const onChangeText = jest.fn();
        await wrap(
            <BotComposer
                value="  Hello bot  "
                streaming={false}
                onChangeText={onChangeText}
                onSend={onSend}
                onStop={jest.fn()}
            />,
        );
        await fireEvent.changeText(screen.getByTestId("bot-composer-input"), "Next draft");
        expect(onChangeText).toHaveBeenCalledWith("Next draft");
        await fireEvent.press(screen.getByTestId("bot-send"));
        expect(onSend).toHaveBeenCalledWith("Hello bot");
    });

    it("disables sending and draft changes while the composer is disabled", async () => {
        const onSend = jest.fn();
        const onChangeText = jest.fn();
        await wrap(
            <BotComposer
                value="Hello"
                streaming={false}
                disabled
                onChangeText={onChangeText}
                onSend={onSend}
                onStop={jest.fn()}
            />,
        );
        await fireEvent.changeText(screen.getByTestId("bot-composer-input"), "Changed");
        expect(onChangeText).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("bot-send"));
        expect(onSend).not.toHaveBeenCalled();
        expect(screen.getByTestId("bot-send").props.accessibilityState).toMatchObject({
            disabled: true,
        });
    });

    it("swaps send for stop in the send slot while a turn is streaming", async () => {
        const onStop = jest.fn();
        const onSend = jest.fn();
        await wrap(
            <BotComposer
                value="Queued"
                streaming
                onChangeText={jest.fn()}
                onSend={onSend}
                onStop={onStop}
            />,
        );
        expect(screen.queryByTestId("bot-send")).toBeNull();
        const stop = screen.getByTestId("bot-stop");
        expect(stop.props.accessibilityLabel).toBe(translate("assistant.stop"));
        expect(flattenedStyle(stop.props.style).width).toBe(44);
        await fireEvent.press(stop);
        expect(onStop).toHaveBeenCalledTimes(1);
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the thread error above the field", async () => {
        await wrap(
            <BotComposer
                value="Hello"
                streaming={false}
                error={translate("assistant.error")}
                onChangeText={jest.fn()}
                onSend={jest.fn()}
                onStop={jest.fn()}
            />,
        );
        expect(screen.getByTestId("bot-thread-error").props.children).toBe(
            translate("assistant.error"),
        );
        expect(screen.getByTestId("bot-thread-error")).toBeTruthy();
    });
});
