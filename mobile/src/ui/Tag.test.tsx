import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { renderWithTheme } from "./testUtils";
import { Tag } from "./Tag";

describe("Tag", () => {
    it("uses the 4px radius, 22px height and uppercase label caps", async () => {
        await renderWithTheme(<Tag testID="tag">Invite</Tag>);
        const style = StyleSheet.flatten(screen.getByTestId("tag").props.style);
        expect(style.borderRadius).toBe(4);
        expect(style.height).toBe(22);
        expect(style.backgroundColor).toBe("#212529");
        const text = StyleSheet.flatten(screen.getByText("Invite").props.style);
        expect(text.textTransform).toBe("uppercase");
        expect(text.fontSize).toBe(10);
    });

    it("distinguishes tiers by text hierarchy and never adds a border", async () => {
        await renderWithTheme(
            <>
                <Tag testID="strong" tier="strong">Owner</Tag>
                <Tag testID="default" tier="default">Agent</Tag>
                <Tag testID="quiet" tier="quiet">Label</Tag>
            </>,
            "light",
        );
        expect(StyleSheet.flatten(screen.getByTestId("strong").props.style).borderWidth).toBeUndefined();
        expect(StyleSheet.flatten(screen.getByTestId("strong").props.style).borderColor).toBeUndefined();
        expect(StyleSheet.flatten(screen.getByText("Owner").props.style).color).toBe("#0e1114");
        expect(StyleSheet.flatten(screen.getByText("Agent").props.style).color).toBe("#2b3138");
        expect(StyleSheet.flatten(screen.getByText("Label").props.style).color).toBe("#4c545d");
    });

    it("uses soft tone backgrounds with readable ink", async () => {
        await renderWithTheme(
            <Tag testID="accent" tone="accent">
                Waiting
            </Tag>,
        );
        expect(StyleSheet.flatten(screen.getByTestId("accent").props.style).backgroundColor).toBe("#372c1a");
        expect(StyleSheet.flatten(screen.getByText("Waiting").props.style).color).toBe("#ffe4ba");
    });
});
