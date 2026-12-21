import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Button } from "./Button";
import { renderWithTheme } from "./testUtils";

describe("Button", () => {
    it("renders a primary opaque button with the accent text token", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Button testID="cta" variant="primary" onPress={onPress}>
                Save
            </Button>,
        );
        const node = screen.getByTestId("cta");
        const style = StyleSheet.flatten(node.props.style);
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Save");
        expect(style.backgroundColor).toBe("#f5a623");
        expect(style.borderColor).toBe("transparent");
        expect(style.minHeight).toBe(44);
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("follows the light theme tokens", async () => {
        await renderWithTheme(
            <Button testID="secondary" variant="secondary">
                Cancel
            </Button>,
            "light",
        );
        const style = StyleSheet.flatten(screen.getByTestId("secondary").props.style);
        expect(style.backgroundColor).toBe("#c6cdd5");
    });

    it("blocks presses while loading and announces busy state", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Button testID="loading" loading onPress={onPress}>
                Sending
            </Button>,
        );
        const node = screen.getByTestId("loading");
        expect(node.props.accessibilityState).toEqual({ disabled: true, busy: true });
        expect(screen.getByText("Sending")).toBeTruthy();
        expect(screen.getByTestId("loading-spinner")).toBeTruthy();
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the disabled reason and disables interaction", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Button
                testID="disabled"
                disabled
                disabledReason="Fill the message first"
                onPress={onPress}
            >
                Send
            </Button>,
        );
        const node = screen.getByTestId("disabled");
        expect(node.props.accessibilityState).toEqual({ disabled: true, busy: false });
        expect(node.props.accessibilityHint).toBe("Fill the message first");
        expect(screen.getByTestId("disabled-reason").props.children).toBe("Fill the message first");
        expect(StyleSheet.flatten(node.props.style).opacity).toBe(0.4);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the focus ring border token on focus", async () => {
        await renderWithTheme(
            <Button testID="focusable" variant="subtle">
                Focus
            </Button>,
        );
        const node = screen.getByTestId("focusable");
        await fireEvent(node, "focus");
        expect(StyleSheet.flatten(node.props.style).borderColor).toBe("#f5a623");
        await fireEvent(node, "blur");
        expect(StyleSheet.flatten(node.props.style).borderColor).toBe("transparent");
    });
});
