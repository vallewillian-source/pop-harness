import "./testMocks";
import { screen } from "@testing-library/react-native";
import { SelectionMark } from "./SelectionMark";
import { flattenedStyle, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

type RenderedNode = {
    type?: string;
    children?: RenderedNode[] | null;
};

function treeHasType(node: RenderedNode | RenderedNode[] | null, pattern: RegExp): boolean {
    if (node === null) return false;
    if (Array.isArray(node)) return node.some((child) => treeHasType(child, pattern));
    if (node.type !== undefined && pattern.test(node.type)) return true;
    return treeHasType(node.children ?? null, pattern);
}

describe("SelectionMark", () => {
    it("fills an empty square with the reader line token and no check", async () => {
        await renderWithTheme(<SelectionMark testID="mark" checked={false} />);
        const node = screen.getByTestId("mark");
        const style = flattenedStyle(node.props.style);
        expect(style.backgroundColor).toBe("#7c848c");
        expect(style.width).toBe(22);
        expect(style.height).toBe(22);
        expect(style.borderRadius).toBe(4);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(treeHasType(screen.toJSON() as RenderedNode | RenderedNode[] | null, /path/i)).toBe(
            false,
        );
    });

    it("fills a checked square with amber and shows the check mark", async () => {
        await renderWithTheme(<SelectionMark testID="mark" checked />, "light");
        const node = screen.getByTestId("mark");
        const style = flattenedStyle(node.props.style);
        expect(style.backgroundColor).toBe("#f5a623");
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(treeHasType(screen.toJSON() as RenderedNode | RenderedNode[] | null, /path/i)).toBe(
            true,
        );
    });

    it("renders a round option marker for single choice", async () => {
        await renderWithTheme(
            <>
                <SelectionMark testID="round-empty" checked={false} shape="round" />
                <SelectionMark testID="round-checked" checked shape="round" />
            </>,
        );
        const empty = flattenedStyle(screen.getByTestId("round-empty").props.style);
        const checked = flattenedStyle(screen.getByTestId("round-checked").props.style);
        expect(empty.borderRadius).toBe(9999);
        expect(checked.borderRadius).toBe(9999);
        expect(checked.backgroundColor).toBe("#f5a623");
    });

    it("dims the mark when disabled", async () => {
        await renderWithTheme(<SelectionMark testID="mark" checked={false} disabled />);
        expect(flattenedStyle(screen.getByTestId("mark").props.style).opacity).toBe(0.4);
    });
});
