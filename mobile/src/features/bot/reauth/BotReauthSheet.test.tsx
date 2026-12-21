jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("../../../session", () => ({
    useSession: () => ({
        session: {
            user: {
                id: "usr_1",
                email: "owner@example.test",
                display_name: "Owner",
                organizations: [],
            },
        },
    }),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { BotReauthSheet } from "./BotReauthSheet";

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

describe("BotReauthSheet", () => {
    it("prefills the session e-mail and requires a password before confirming", async () => {
        const onConfirm = jest.fn();
        const onCancel = jest.fn();
        await wrap(
            <BotReauthSheet
                visible
                busy={false}
                error={null}
                onConfirm={onConfirm}
                onCancel={onCancel}
            />,
        );
        expect(screen.getByTestId("bot-reauth-sheet").props.role).toBe("dialog");
        expect(screen.getByText(translate("assistant.reauthTitle"))).toBeTruthy();
        expect(screen.getByText(translate("assistant.reauthDescription"))).toBeTruthy();
        expect(screen.getByTestId("bot-reauth-email-input").props.value).toBe(
            "owner@example.test",
        );
        expect(screen.getByTestId("bot-reauth-password-input").props.value).toBe("");
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        expect(onConfirm).not.toHaveBeenCalled();
        await fireEvent.changeText(
            screen.getByTestId("bot-reauth-password-input"),
            "correct horse",
        );
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        expect(onConfirm).toHaveBeenCalledTimes(1);
        expect(onConfirm).toHaveBeenCalledWith("owner@example.test", "correct horse");
        expect(onCancel).not.toHaveBeenCalled();
    });

    it("uses an edited e-mail in the confirmation", async () => {
        const onConfirm = jest.fn();
        await wrap(
            <BotReauthSheet
                visible
                busy={false}
                error={null}
                onConfirm={onConfirm}
                onCancel={jest.fn()}
            />,
        );
        await fireEvent.changeText(
            screen.getByTestId("bot-reauth-email-input"),
            "  other@example.test  ",
        );
        await fireEvent.changeText(screen.getByTestId("bot-reauth-password-input"), "secret");
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        expect(onConfirm).toHaveBeenCalledWith("other@example.test", "secret");
    });

    it("shows the error and disables the actions while busy", async () => {
        const onConfirm = jest.fn();
        const onCancel = jest.fn();
        await wrap(
            <BotReauthSheet
                visible
                busy
                error={translate("assistant.reauthFailed")}
                onConfirm={onConfirm}
                onCancel={onCancel}
            />,
        );
        expect(screen.getByTestId("bot-reauth-error").props.children).toBe(
            translate("assistant.reauthFailed"),
        );
        expect(screen.getByTestId("bot-reauth-confirm").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.changeText(screen.getByTestId("bot-reauth-password-input"), "secret");
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        expect(onConfirm).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("bot-reauth-cancel"));
        expect(onCancel).not.toHaveBeenCalled();
    });

    it("cancels from the button and from the close icon", async () => {
        const onCancel = jest.fn();
        await wrap(
            <BotReauthSheet
                visible
                busy={false}
                error={null}
                onConfirm={jest.fn()}
                onCancel={onCancel}
            />,
        );
        await fireEvent.press(screen.getByTestId("bot-reauth-cancel"));
        expect(onCancel).toHaveBeenCalledTimes(1);
        await fireEvent.press(screen.getByTestId("bot-reauth-sheet-close"));
        expect(onCancel).toHaveBeenCalledTimes(2);
    });
});
