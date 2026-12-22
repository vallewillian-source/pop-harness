import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Button } from "./Button";
import { Card } from "./Card";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

describe("Button", () => {
    it("renders a primary opaque button with the accent text token and no border", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <Button testID="cta" variant="primary" onPress={onPress}>
                Save
            </Button>,
        );
        const node = screen.getByTestId("cta");
        const style = flattenedStyle(node.props.style);
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Save");
        expect(style.backgroundColor).toBe("#f5a623");
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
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
        const node = screen.getByTestId("secondary");
        expect(flattenedStyle(node.props.style).backgroundColor).toBe("#c6cdd5");
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
    });

    it("blocks presses while loading and announces busy state without borders", async () => {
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
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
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
        expect(flattenedStyle(node.props.style).opacity).toBe(0.4);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the 2px outline only on keyboard focus", async () => {
        await renderWithTheme(
            <Button testID="focusable" variant="subtle">
                Focus
            </Button>,
        );
        const node = screen.getByTestId("focusable");
        await fireEvent(node, "focus");
        const focused = flattenedStyle(node.props.style);
        expect(focused.outlineWidth).toBe(2);
        expect(focused.outlineColor).toBe("#f5a623");
        expect(focused.outlineOffset).toBe(2);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
    });

    it("keeps the subtle control on the plane token and drops the outline on tap focus", async () => {
        await renderWithTheme(
            <>
                <Button testID="background" variant="subtle">
                    Background
                </Button>
                <Card>
                    <Button testID="card" variant="subtle">
                        Card
                    </Button>
                </Card>
            </>,
        );
        const background = screen.getByTestId("background");
        const card = screen.getByTestId("card");
        expect(flattenedStyle(background.props.style).backgroundColor).toBe("#212529");
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#2a2f34");
        await fireEvent(card, "pressIn");
        await fireEvent(card, "focus");
        expect(outlineWidth(card.props.style)).toBe(0);
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#35393e");
        expect(positiveBorderWidths(card.props.style)).toEqual([]);
    });

    it("uses the light card plane tokens for the subtle control", async () => {
        await renderWithTheme(
            <>
                <Button testID="background" variant="subtle">
                    Background
                </Button>
                <Card>
                    <Button testID="card" variant="subtle">
                        Card
                    </Button>
                </Card>
            </>,
            "light",
        );
        const background = screen.getByTestId("background");
        const card = screen.getByTestId("card");
        expect(flattenedStyle(background.props.style).backgroundColor).toBe("#c2cad2");
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#ced5dc");
        await fireEvent(card, "focus");
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#bbc3cc");
    });
});
