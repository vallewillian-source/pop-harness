import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { IconClose } from "../icons";
import { IconButton } from "./IconButton";
import { renderWithTheme } from "./testUtils";

describe("IconButton", () => {
    it("exposes the required label and keeps the 44px tap target", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <IconButton testID="close" label="Close" onPress={onPress} size={28}>
                <IconClose size={16} />
            </IconButton>,
        );
        const node = screen.getByTestId("close");
        const style = StyleSheet.flatten(node.props.style);
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Close");
        expect(style.width).toBe(44);
        expect(style.height).toBe(44);
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("renders a spinner and blocks presses while loading", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <IconButton testID="loading" label="Refresh" loading onPress={onPress}>
                <IconClose size={16} />
            </IconButton>,
        );
        const node = screen.getByTestId("loading");
        expect(node.props.accessibilityState).toEqual({ disabled: true, busy: true });
        expect(screen.getByTestId("loading-spinner")).toBeTruthy();
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("disables interaction and dims the control when disabled", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <IconButton testID="disabled" label="Delete" variant="danger" disabled onPress={onPress}>
                <IconClose size={16} />
            </IconButton>,
        );
        const node = screen.getByTestId("disabled");
        expect(node.props.accessibilityState).toEqual({ disabled: true, busy: false });
        expect(StyleSheet.flatten(node.props.style).opacity).toBe(0.4);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the amber focus ring on focus", async () => {
        await renderWithTheme(
            <IconButton testID="focusable" label="More" variant="ghost">
                <IconClose size={16} />
            </IconButton>,
            "light",
        );
        const node = screen.getByTestId("focusable");
        await fireEvent(node, "focus");
        expect(StyleSheet.flatten(node.props.style).borderColor).toBe("#6e4806");
    });
});
