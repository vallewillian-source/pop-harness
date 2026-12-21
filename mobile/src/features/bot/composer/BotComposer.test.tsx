jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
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
        expect(screen.getByText(translate("assistant.composerLabel"))).toBeTruthy();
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

    it("disables sending when the composer is disabled", async () => {
        const onSend = jest.fn();
        await wrap(
            <BotComposer
                value="Hello"
                streaming={false}
                disabled
                onChangeText={jest.fn()}
                onSend={onSend}
                onStop={jest.fn()}
            />,
        );
        await fireEvent.press(screen.getByTestId("bot-send"));
        expect(onSend).not.toHaveBeenCalled();
        expect(screen.getByTestId("bot-composer-input").props.editable).toBe(false);
    });

    it("swaps send for stop while a turn is streaming", async () => {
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
        await fireEvent.press(screen.getByTestId("bot-stop"));
        expect(onStop).toHaveBeenCalledTimes(1);
        expect(onSend).not.toHaveBeenCalled();
    });
});
