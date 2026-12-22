import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Platform } from "react-native";
import { darkTokens } from "../theme";
import { Button } from "./Button";
import { FOCUS_RING_WIDTH, focusModality, focusRing, setFocusModality } from "./focus";
import { outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

describe("focus ring", () => {
    afterEach(() => {
        setFocusModality("pointer");
        setPlatform(originalOS);
    });

    it("returns an external 2px outline only for keyboard focus", () => {
        const visible = focusRing(true, darkTokens);
        expect(FOCUS_RING_WIDTH).toBe(2);
        expect(visible).toEqual({
            outlineWidth: 2,
            outlineStyle: "solid",
            outlineColor: "#f5a623",
            outlineOffset: 2,
        });
        const hidden = focusRing(false, darkTokens);
        expect(hidden.outlineWidth).toBe(0);
        expect((hidden as Record<string, unknown>).borderWidth).toBeUndefined();
    });

    it("shows the outline on keyboard focus on the web and hides it after a pointer interaction", async () => {
        setPlatform("web");
        setFocusModality("keyboard");
        await renderWithTheme(
            <Button testID="web-button" variant="subtle">
                Go
            </Button>,
        );
        const node = screen.getByTestId("web-button");
        await fireEvent(node, "focus");
        expect(outlineWidth(node.props.style)).toBe(2);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent(node, "pressIn");
        await fireEvent(node, "focus");
        expect(focusModality()).toBe("pointer");
        expect(outlineWidth(node.props.style)).toBe(0);
    });

    it("treats native focus as keyboard focus and pointer press as tap focus", async () => {
        await renderWithTheme(
            <Button testID="native-button" variant="subtle">
                Go
            </Button>,
        );
        const node = screen.getByTestId("native-button");
        await fireEvent(node, "focus");
        expect(outlineWidth(node.props.style)).toBe(2);
        await fireEvent(node, "blur");
        expect(outlineWidth(node.props.style)).toBe(0);
        await fireEvent(node, "pressIn");
        await fireEvent(node, "focus");
        expect(outlineWidth(node.props.style)).toBe(0);
    });
});
