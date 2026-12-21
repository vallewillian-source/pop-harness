import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { darkTokens, lightTokens } from "../theme";
import { DepartmentSeal, departmentInitial, departmentTone, departmentToneColor } from "./DepartmentSeal";
import { renderWithTheme } from "./testUtils";

describe("DepartmentSeal", () => {
    it("normalizes initials and hashes ids into four tones", () => {
        expect(departmentInitial("comercial")).toBe("C");
        expect(departmentInitial("")).toBe("?");
        expect(departmentTone("sales")).toBe(departmentTone("sales"));
        expect(departmentTone("sales")).toBeGreaterThanOrEqual(0);
        expect(departmentTone("sales")).toBeLessThan(4);
        expect(departmentToneColor(0, darkTokens)).toBe("#14b8a6");
        expect(departmentToneColor(1, darkTokens)).toBe("#3b82f6");
        expect(departmentToneColor(2, darkTokens)).toBe("#a855f7");
        expect(departmentToneColor(3, darkTokens)).toBe("#06b6d4");
    });

    it("renders the initial square with popOnIdentity ink", async () => {
        await renderWithTheme(<DepartmentSeal testID="seal" id="sales" name="Sales" size={28} />);
        const node = screen.getByTestId("seal");
        expect(node.props.accessibilityRole).toBe("image");
        expect(node.props.accessibilityLabel).toBe("Sales");
        expect(screen.getByText("S")).toBeTruthy();
        expect(StyleSheet.flatten(node.props.style).borderRadius).toBe(8);
        expect(StyleSheet.flatten(node.props.style).backgroundColor).toBe(
            departmentToneColor(departmentTone("sales"), darkTokens),
        );
        expect(StyleSheet.flatten(screen.getByText("S").props.style).color).toBe("#101213");
    });

    it("uses the light identity palette and can be decorative", async () => {
        await renderWithTheme(
            <DepartmentSeal testID="seal" id="support" name="Support" size={20} decorative />,
            "light",
        );
        const node = screen.getByTestId("seal", { includeHiddenElements: true });
        expect(node.props.accessibilityElementsHidden).toBe(true);
        expect(StyleSheet.flatten(node.props.style).backgroundColor).toBe(
            departmentToneColor(departmentTone("support"), lightTokens),
        );
        expect(StyleSheet.flatten(node.props.style).borderRadius).toBe(6);
    });
});
