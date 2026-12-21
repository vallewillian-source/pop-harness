import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { TextField } from "./TextField";
import { renderWithTheme } from "./testUtils";

describe("TextField", () => {
    it("renders the label, hint and editable value", async () => {
        const onChangeText = jest.fn();
        await renderWithTheme(
            <TextField
                testID="email"
                label="E-mail"
                required
                hint="Used to sign in"
                value="ana@example.com"
                onChangeText={onChangeText}
            />,
        );
        const input = screen.getByTestId("email-input");
        expect(input.props.accessibilityLabel).toBe("E-mail");
        expect(input.props.accessibilityHint).toBe("Used to sign in");
        expect(input.props.value).toBe("ana@example.com");
        expect(input.props.editable).toBe(true);
        expect(screen.getByText("E-mail")).toBeTruthy();
        expect(screen.getByText("*")).toBeTruthy();
        expect(screen.getByTestId("email-hint").props.children).toBe("Used to sign in");
        await fireEvent.changeText(input, "bia@example.com");
        expect(onChangeText).toHaveBeenCalledWith("bia@example.com");
    });

    it("shows the error state with danger border and message", async () => {
        await renderWithTheme(
            <TextField
                testID="email"
                label="E-mail"
                value="bad"
                onChangeText={jest.fn()}
                error="Enter a valid e-mail"
            />,
        );
        expect(screen.getByTestId("email-error").props.children).toBe("Enter a valid e-mail");
        const input = screen.getByTestId("email-input");
        expect(input.props.accessibilityHint).toBe("Enter a valid e-mail");
        const box = screen.getByTestId("email-box");
        expect(StyleSheet.flatten(box.props.style).borderColor).toBe("#f28b8b");
    });

    it("focuses with the amber ring and returns to transparent blur", async () => {
        await renderWithTheme(
            <TextField testID="name" label="Name" value="" onChangeText={jest.fn()} />,
        );
        const input = screen.getByTestId("name-input");
        await fireEvent(input, "focus");
        expect(StyleSheet.flatten(screen.getByTestId("name-box").props.style).borderColor).toBe(
            "#f5a623",
        );
        await fireEvent(input, "blur");
        expect(StyleSheet.flatten(screen.getByTestId("name-box").props.style).borderColor).toBe(
            "transparent",
        );
    });

    it("disables the input and shows the reason", async () => {
        await renderWithTheme(
            <TextField
                testID="locked"
                label="Locked"
                value="value"
                disabled
                disabledReason="Managed by the organization"
                onChangeText={jest.fn()}
            />,
        );
        const input = screen.getByTestId("locked-input");
        expect(input.props.editable).toBe(false);
        expect(input.props.accessibilityState).toEqual({ disabled: true });
        expect(screen.getByTestId("locked-reason").props.children).toBe(
            "Managed by the organization",
        );
        expect(StyleSheet.flatten(screen.getByTestId("locked-box").props.style).opacity).toBe(0.4);
    });
});
