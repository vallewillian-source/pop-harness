import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Skeleton } from "./Skeleton";
import { renderWithTheme } from "./testUtils";

describe("Skeleton", () => {
    it("keeps the final geometry and hides itself from assistive tech", async () => {
        await renderWithTheme(
            <Skeleton testID="block" width={180} height={20} radius="card" />,
            "light",
        );
        const node = screen.getByTestId("block", { includeHiddenElements: true });
        const style = StyleSheet.flatten(node.props.style);
        expect(style.width).toBe(180);
        expect(style.height).toBe(20);
        expect(style.borderRadius).toBe(14);
        expect(style.backgroundColor).toBe("#bbc3cc");
        expect(node.props.accessibilityElementsHidden).toBe(true);
        expect(node.props.importantForAccessibility).toBe("no-hide-descendants");
        expect(node.props["aria-hidden"]).toBe(true);
    });

    it("renders multiple lines with a shorter closing line", async () => {
        await renderWithTheme(<Skeleton testID="lines" lines={3} height={12} />);
        const line0 = screen.getByTestId("lines-line-0", { includeHiddenElements: true });
        const line1 = screen.getByTestId("lines-line-1", { includeHiddenElements: true });
        const line2 = screen.getByTestId("lines-line-2", { includeHiddenElements: true });
        expect(line0).toBeTruthy();
        expect(line1).toBeTruthy();
        expect(line2).toBeTruthy();
        expect(StyleSheet.flatten(line0.props.style).width).toBe("100%");
        expect(StyleSheet.flatten(line2.props.style).width).toBe("62%");
    });
});
