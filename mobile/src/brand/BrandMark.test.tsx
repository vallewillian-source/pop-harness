jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import { StyleSheet, Text, TouchableOpacity } from "react-native";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { ThemeProvider, useTheme } from "../theme";
import { BrandLockup, BrandSymbol } from "./BrandMark";

const SYMBOL =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><path d="M1 1h98" fill="#111111"/></svg>';
const LOCKUP_DARK =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M2 2h196" fill="#222222"/></svg>';
const LOCKUP_LIGHT =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M3 3h194" fill="#333333"/></svg>';

const BRAND = { symbol: SYMBOL, lockupDark: LOCKUP_DARK, lockupLight: LOCKUP_LIGHT };

function ThemeSwitcher() {
    const { setTheme } = useTheme();
    return (
        <TouchableOpacity testID="to-light" onPress={() => setTheme("light")}>
            <Text>light</Text>
        </TouchableOpacity>
    );
}

describe("BrandMark", () => {
    it("renders the symbol at 28 dp height with transparent background and no accessibility", async () => {
        const { toJSON } = await render(
            <ThemeProvider>
                <BrandSymbol brand={BRAND} testID="brand-symbol" />
            </ThemeProvider>,
        );
        const mark = screen.getByTestId("brand-symbol", { hidden: true });
        const style = StyleSheet.flatten(mark.props.style);
        expect(style.height).toBe(28);
        expect(style.width).toBe(56);
        expect(style.backgroundColor).toBe("transparent");
        expect(mark.props.accessible).toBe(false);
        expect(mark.props.importantForAccessibility).toBe("no-hide-descendants");
        expect(JSON.stringify(toJSON())).toContain("M1 1h98");
    });

    it("renders nothing without brand art", async () => {
        await render(
            <ThemeProvider>
                <BrandSymbol brand={null} testID="brand-symbol" />
                <BrandLockup brand={{}} testID="brand-lockup" />
            </ThemeProvider>,
        );
        expect(screen.queryByTestId("brand-symbol")).toBeNull();
        expect(screen.queryByTestId("brand-lockup")).toBeNull();
    });

    it("chooses the lockup by theme", async () => {
        const { toJSON } = await render(
            <ThemeProvider>
                <ThemeSwitcher />
                <BrandLockup brand={BRAND} testID="brand-lockup" />
            </ThemeProvider>,
        );
        expect(JSON.stringify(toJSON())).toContain("M2 2h196");
        await fireEvent.press(screen.getByTestId("to-light"));
        expect(JSON.stringify(toJSON())).toContain("M3 3h194");
        const style = StyleSheet.flatten(screen.getByTestId("brand-lockup", { hidden: true }).props.style);
        expect(style.height).toBe(28);
        expect(style.width).toBe(112);
        expect(style.backgroundColor).toBe("transparent");
    });

    it("renders nothing when no embedded brand exists", async () => {
        await render(
            <ThemeProvider>
                <BrandSymbol testID="brand-symbol" />
            </ThemeProvider>,
        );
        expect(screen.queryByTestId("brand-symbol")).toBeNull();
    });
});
