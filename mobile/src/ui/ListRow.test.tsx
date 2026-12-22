import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Avatar } from "./Avatar";
import { Badge } from "./Badge";
import { ListRow } from "./ListRow";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

describe("ListRow", () => {
    it("renders title, description, meta, leading media and trailing badge", async () => {
        await renderWithTheme(
            <ListRow
                testID="row"
                title="Maria Silva"
                description="Can I reschedule?"
                meta="10:42"
                leading={<Avatar name="Maria Silva" size={32} />}
                trailing={<Badge count={2} />}
            />,
        );
        expect(screen.getByText("Maria Silva")).toBeTruthy();
        expect(screen.getByText("Can I reschedule?")).toBeTruthy();
        expect(screen.getByText("10:42")).toBeTruthy();
        expect(screen.getByText("MS")).toBeTruthy();
        expect(screen.getByText("2")).toBeTruthy();
        const node = screen.getByTestId("row");
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
    });

    it("presses and exposes selection state with the accent ink label", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <ListRow
                testID="row"
                title="Maria Silva"
                description="Waiting"
                selected
                onPress={onPress}
            />,
            "light",
        );
        const node = screen.getByTestId("row");
        expect(node.props.accessibilityRole).toBe("button");
        expect(node.props.accessibilityLabel).toBe("Maria Silva, Waiting");
        expect(node.props.accessibilityState).toEqual({ selected: true, disabled: false });
        const style = flattenedStyle(node.props.style);
        expect(style.backgroundColor).toBe("#c2cad2");
        expect(flattenedStyle(screen.getByText("Maria Silva").props.style).color).toBe("#6e4806");
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("blocks presses and dims when disabled without a divider", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <ListRow testID="row" title="Closed" onPress={onPress} disabled />,
        );
        const node = screen.getByTestId("row");
        expect(node.props.accessibilityState).toEqual({ selected: false, disabled: true });
        expect(flattenedStyle(node.props.style).opacity).toBe(0.4);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });

    it("shows the 2px outline only on keyboard focus and none on tap focus", async () => {
        await renderWithTheme(
            <ListRow testID="row" title="Maria Silva" onPress={jest.fn()} />,
        );
        const node = screen.getByTestId("row");
        await fireEvent(node, "focus");
        const focused = flattenedStyle(node.props.style);
        expect(focused.outlineWidth).toBe(2);
        expect(focused.outlineColor).toBe("#f5a623");
        expect(focused.outlineOffset).toBe(2);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent(node, "pressIn");
        await fireEvent(node, "focus");
        expect(outlineWidth(node.props.style)).toBe(0);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
    });
});
