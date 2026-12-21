import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Card } from "./Card";
import { AppText } from "./AppText";
import { renderWithTheme } from "./testUtils";

describe("Card", () => {
    it("renders a static card on the recessed card token", async () => {
        await renderWithTheme(
            <Card testID="card" padding="lg">
                <AppText>Body</AppText>
            </Card>,
            "light",
        );
        const style = StyleSheet.flatten(screen.getByTestId("card").props.style);
        expect(style.backgroundColor).toBe("#c2cad2");
        expect(style.padding).toBe(12);
        expect(style.borderRadius).toBe(14);
        expect(screen.getByText("Body")).toBeTruthy();
    });

    it("presses and focuses like a button when interactive", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Card testID="pressable" onPress={onPress} accessibilityLabel="Open details">
                <AppText>Details</AppText>
            </Card>,
        );
        const node = screen.getByTestId("pressable");
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Open details");
        await fireEvent(node, "focus");
        expect(StyleSheet.flatten(node.props.style).borderColor).toBe("#f5a623");
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("blocks presses when disabled", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Card testID="disabled" onPress={onPress} disabled>
                <AppText>Details</AppText>
            </Card>,
        );
        const node = screen.getByTestId("disabled");
        expect(node.props.accessibilityState).toEqual({ disabled: true });
        expect(StyleSheet.flatten(node.props.style).opacity).toBe(0.4);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });
});
