import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { IconClose } from "../icons";
import { Card } from "./Card";
import { IconButton } from "./IconButton";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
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
        const style = flattenedStyle(node.props.style);
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Close");
        expect(style.width).toBe(44);
        expect(style.height).toBe(44);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("renders a spinner and blocks presses while loading without borders", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <IconButton testID="loading" label="Refresh" loading onPress={onPress}>
                <IconClose size={16} />
            </IconButton>,
        );
        const node = screen.getByTestId("loading");
        expect(node.props.accessibilityState).toEqual({ disabled: true, busy: true });
        expect(screen.getByTestId("loading-spinner")).toBeTruthy();
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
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
        expect(flattenedStyle(node.props.style).opacity).toBe(0.4);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the 2px outline only on keyboard focus", async () => {
        await renderWithTheme(
            <IconButton testID="focusable" label="More" variant="ghost">
                <IconClose size={16} />
            </IconButton>,
            "light",
        );
        const node = screen.getByTestId("focusable");
        await fireEvent(node, "focus");
        const focused = flattenedStyle(node.props.style);
        expect(focused.outlineWidth).toBe(2);
        expect(focused.outlineColor).toBe("#6e4806");
        expect(focused.outlineOffset).toBe(2);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
    });

    it("reads the plane for subtle and ghost variants and drops the outline on tap focus", async () => {
        await renderWithTheme(
            <>
                <IconButton testID="background" label="Background" variant="subtle">
                    <IconClose size={16} />
                </IconButton>
                <Card>
                    <IconButton testID="card" label="Card" variant="subtle">
                        <IconClose size={16} />
                    </IconButton>
                    <IconButton testID="ghost" label="Ghost" variant="ghost">
                        <IconClose size={16} />
                    </IconButton>
                </Card>
            </>,
            "light",
        );
        const background = screen.getByTestId("background");
        const card = screen.getByTestId("card");
        const ghost = screen.getByTestId("ghost");
        expect(flattenedStyle(background.props.style).backgroundColor).toBe("#c2cad2");
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#ced5dc");
        expect(flattenedStyle(ghost.props.style).backgroundColor).toBe("transparent");
        await fireEvent(card, "pressIn");
        await fireEvent(card, "focus");
        expect(outlineWidth(card.props.style)).toBe(0);
        expect(flattenedStyle(card.props.style).backgroundColor).toBe("#bbc3cc");
        expect(positiveBorderWidths(card.props.style)).toEqual([]);
    });
});
