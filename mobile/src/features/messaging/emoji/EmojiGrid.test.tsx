import "../../../ui/testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { renderWithTheme } from "../../../ui/testUtils";
import { flattenedStyle } from "../../../ui/testStyles";
import { EmojiGrid, emojiRows, gridCellSize, gridColumnsForWidth, type EmojiGridItem } from "./EmojiGrid";

function items(count: number): EmojiGridItem[] {
    return Array.from({ length: count }, (_, index) => ({
        key: `k${String(index)}`,
        unicode: "😀",
        label: `emoji ${String(index)}`,
    }));
}

describe("EmojiGrid", () => {
    it("picks 7 or 8 columns with cells of at least 44", () => {
        expect(gridColumnsForWidth(320)).toBe(7);
        expect(gridColumnsForWidth(360)).toBe(8);
        expect(gridColumnsForWidth(390)).toBe(8);
        expect(gridCellSize(320, gridColumnsForWidth(320))).toBeGreaterThanOrEqual(44);
        expect(gridCellSize(360, gridColumnsForWidth(360))).toBeGreaterThanOrEqual(44);
        expect(gridCellSize(300, 7)).toBe(44);
    });

    it("groups items into rows of the grid width", () => {
        const rows = emojiRows(items(10), 4);
        expect(rows.map((row) => row.length)).toEqual([4, 4, 2]);
    });

    it("renders cells of at least 44 and reports the tapped emoji", async () => {
        const onSelect = jest.fn();
        const list = items(20);
        await renderWithTheme(
            <EmojiGrid
                testID="grid"
                items={list}
                columns={7}
                cellSize={45}
                onSelect={onSelect}
            />,
        );
        const cell = screen.getByTestId("grid-cell-k0");
        const style = flattenedStyle(cell.props.style);
        expect(style.width).toBeGreaterThanOrEqual(44);
        expect(style.height).toBeGreaterThanOrEqual(44);
        expect(cell.props.accessibilityLabel).toBe("emoji 0");
        expect(cell.props.accessibilityRole).toBe("button");
        await fireEvent.press(cell);
        expect(onSelect).toHaveBeenCalledWith(list[0]);
    });

    it("draws only the visible rows of a large list", async () => {
        await renderWithTheme(
            <EmojiGrid
                testID="grid"
                items={items(1000)}
                columns={8}
                cellSize={45}
                onSelect={jest.fn()}
            />,
        );
        const rendered = screen.queryAllByRole("button");
        expect(rendered.length).toBeGreaterThan(0);
        expect(rendered.length).toBeLessThan(200);
    });
});
