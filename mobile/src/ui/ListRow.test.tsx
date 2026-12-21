import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Avatar } from "./Avatar";
import { Badge } from "./Badge";
import { ListRow } from "./ListRow";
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
        const style = StyleSheet.flatten(node.props.style);
        expect(style.backgroundColor).toBe("#c2cad2");
        expect(StyleSheet.flatten(screen.getByText("Maria Silva").props.style).color).toBe("#6e4806");
        await fireEvent.press(node);
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("blocks presses and dims when disabled", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <ListRow testID="row" title="Closed" onPress={onPress} disabled showDivider />,
        );
        const node = screen.getByTestId("row");
        expect(node.props.accessibilityState).toEqual({ selected: false, disabled: true });
        expect(StyleSheet.flatten(node.props.style).opacity).toBe(0.4);
        expect(StyleSheet.flatten(node.props.style).borderBottomWidth).toBe(1);
        await fireEvent.press(node);
        expect(onPress).not.toHaveBeenCalled();
    });
});
