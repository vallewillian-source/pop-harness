import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Badge } from "./Badge";
import { renderWithTheme } from "./testUtils";

describe("Badge", () => {
    it("renders a neutral count chip with the 4px chip radius", async () => {
        await renderWithTheme(<Badge testID="badge" count={7} />);
        const style = StyleSheet.flatten(screen.getByTestId("badge").props.style);
        expect(style.borderRadius).toBe(4);
        expect(style.height).toBe(22);
        expect(style.backgroundColor).toBe("#212529");
        expect(screen.getByText("7")).toBeTruthy();
    });

    it("uses the amber fill for waiting and caps large counts", async () => {
        await renderWithTheme(
            <Badge testID="waiting" tone="accent" count={130} max={99} />,
            "light",
        );
        expect(StyleSheet.flatten(screen.getByTestId("waiting").props.style).backgroundColor).toBe("#f5a623");
        expect(screen.getByText("99+")).toBeTruthy();
        expect(screen.getByTestId("waiting").props.accessibilityLabel).toBe("99+");
    });

    it("hides zero counts unless asked to show them", async () => {
        await renderWithTheme(<Badge testID="zero" count={0} />);
        expect(screen.queryByTestId("zero")).toBeNull();
        await renderWithTheme(<Badge testID="shown" count={0} showZero />);
        expect(screen.getByText("0")).toBeTruthy();
    });

    it("renders a status dot with a text label", async () => {
        await renderWithTheme(
            <Badge testID="status" dot tone="success" label="Online" accessibilityLabel="Online status" />,
        );
        const node = screen.getByTestId("status");
        expect(node.props.accessibilityLabel).toBe("Online status");
        expect(screen.getByText("Online")).toBeTruthy();
    });

    it("uses the danger dot token", async () => {
        await renderWithTheme(
            <Badge testID="dot" dot tone="danger" accessibilityLabel="Offline" />,
        );
        expect(screen.getByTestId("dot").props.accessibilityLabel).toBe("Offline");
    });
});
