jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { useState } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { InternalComposer } from "./InternalComposer";

function Harness({
    initial = "",
    sending = false,
    readOnly = false,
    error = null,
    onSend,
}: {
    initial?: string;
    sending?: boolean;
    readOnly?: boolean;
    error?: string | null;
    onSend: (text: string) => void;
}) {
    const [value, setValue] = useState(initial);
    return (
        <ThemeProvider>
            <I18nProvider>
                <InternalComposer
                    value={value}
                    onChange={setValue}
                    onSend={(text) => {
                        onSend(text);
                        setValue("");
                    }}
                    sending={sending}
                    readOnly={readOnly}
                    placeholder="Internal message to Leo…"
                    error={error}
                />
            </I18nProvider>
        </ThemeProvider>
    );
}

beforeEach(() => {
    setLocale("en-US");
});

afterEach(() => {
    setLocale("en-US");
});

describe("InternalComposer", () => {
    it("sends the trimmed text and clears the field", async () => {
        const onSend = jest.fn();
        await render(<Harness onSend={onSend} />);
        expect(screen.getByTestId("internal-send").props.accessibilityState).toMatchObject({
            disabled: true,
        });
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "  On my way  ");
        await fireEvent.press(screen.getByTestId("internal-send"));
        expect(onSend).toHaveBeenCalledWith("On my way");
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });

    it("submits from the keyboard action", async () => {
        const onSend = jest.fn();
        await render(<Harness onSend={onSend} />);
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Hello");
        await fireEvent(screen.getByTestId("internal-composer-input"), "submitEditing");
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("does not send twice while a send is pending", async () => {
        const onSend = jest.fn();
        await render(<Harness initial="Hello" sending onSend={onSend} />);
        const send = screen.getByTestId("internal-send");
        expect(send.props.accessibilityState).toMatchObject({ disabled: true, busy: true });
        await fireEvent.press(send);
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the read-only reason and blocks sending", async () => {
        const onSend = jest.fn();
        await render(<Harness initial="Hello" readOnly onSend={onSend} />);
        expect(
            screen.getByText("Your profile reads the internal conversations, without sending messages."),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-send"));
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the send error", async () => {
        await render(
            <Harness
                initial="Hello"
                error="Could not send the message."
                onSend={() => undefined}
            />,
        );
        expect(screen.getByTestId("internal-composer-error")).toBeTruthy();
        expect(screen.getByText("Could not send the message.")).toBeTruthy();
    });
});
