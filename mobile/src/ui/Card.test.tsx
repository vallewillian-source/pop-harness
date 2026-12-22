import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Card } from "./Card";
import { AppText } from "./AppText";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

describe("Card", () => {
    it("renders a static card on the recessed card token without borders", async () => {
        await renderWithTheme(
            <Card testID="card" padding="lg">
                <AppText>Body</AppText>
            </Card>,
            "light",
        );
        const node = screen.getByTestId("card");
        const style = flattenedStyle(node.props.style);
        expect(style.backgroundColor).toBe("#c2cad2");
        expect(style.padding).toBe(12);
        expect(style.borderRadius).toBe(14);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        expect(screen.getByText("Body")).toBeTruthy();
    });

    it("presses and shows the keyboard focus outline when interactive", async () => {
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
        const focused = flattenedStyle(node.props.style);
        expect(focused.outlineWidth).toBe(2);
        expect(focused.outlineColor).toBe("#f5a623");
        expect(focused.outlineOffset).toBe(2);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("does not show the focus outline on tap focus", async () => {
        await renderWithTheme(
            <Card testID="pressable" onPress={jest.fn()}>
                <AppText>Details</AppText>
            </Card>,
        );
        const node = screen.getByTestId("pressable");
        await fireEvent(node, "pressIn");
        await fireEvent(node, "focus");
        expect(outlineWidth(node.props.style)).toBe(0);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
    });

    it("blocks presses when disabled with no border or outline", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Card testID="disabled" onPress={onPress} disabled>
                <AppText>Details</AppText>
            </Card>,
        );
        const node = screen.getByTestId("disabled");
        expect(node.props.accessibilityState).toEqual({ disabled: true });
        expect(flattenedStyle(node.props.style).opacity).toBe(0.4);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });
});
