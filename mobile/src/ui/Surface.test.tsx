import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Surface } from "./Surface";
import { AppText } from "./AppText";
import { renderWithTheme } from "./testUtils";

describe("Surface", () => {
    it("renders the panel plane with the token background", async () => {
        await renderWithTheme(
            <Surface testID="panel" tone="panel" padding="xl">
                <AppText>Content</AppText>
            </Surface>,
        );
        const style = StyleSheet.flatten(screen.getByTestId("panel").props.style);
        expect(style.backgroundColor).toBe("#151719");
        expect(style.padding).toBe(16);
        expect(style.borderRadius).toBe(14);
    });

    it("uses the recessed card token in light and supports tinted tones", async () => {
        await renderWithTheme(
            <>
                <Surface testID="card" tone="card" />
                <Surface testID="danger" tone="danger" rounded="chip" bordered />
            </>,
            "light",
        );
        const card = StyleSheet.flatten(screen.getByTestId("card").props.style);
        expect(card.backgroundColor).toBe("#c2cad2");
        const danger = StyleSheet.flatten(screen.getByTestId("danger").props.style);
        expect(danger.backgroundColor).toBe("#f0d9db");
        expect(danger.borderRadius).toBe(4);
        expect(danger.borderWidth).toBe(1);
    });
});
