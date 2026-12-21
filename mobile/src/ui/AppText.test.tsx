import "./testMocks";
import { screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { AppText } from "./AppText";
import { renderWithTheme } from "./testUtils";

describe("AppText", () => {
    it("renders the chosen typography variant and primary tone", async () => {
        await renderWithTheme(<AppText testID="text" variant="titleMd">Heading</AppText>);
        const node = screen.getByTestId("text");
        const style = StyleSheet.flatten(node.props.style);
        expect(node.props.children).toBe("Heading");
        expect(style.fontSize).toBe(18);
        expect(style.fontFamily).toBe("IBMPlexSans_600SemiBold");
        expect(style.color).toBe("#eef1f4");
    });

    it("uppercases label caps and eyebrow variants", async () => {
        await renderWithTheme(
            <>
                <AppText testID="caps" variant="labelCaps">tag</AppText>
                <AppText testID="eyebrow" variant="eyebrow">section</AppText>
            </>,
        );
        expect(StyleSheet.flatten(screen.getByTestId("caps").props.style).textTransform).toBe("uppercase");
        expect(StyleSheet.flatten(screen.getByTestId("eyebrow").props.style).textTransform).toBe("uppercase");
    });

    it("maps tones to tokens and follows the light theme", async () => {
        await renderWithTheme(<AppText testID="danger" tone="danger">Error</AppText>, "light");
        expect(StyleSheet.flatten(screen.getByTestId("danger").props.style).color).toBe("#a61d1d");
        await renderWithTheme(<AppText testID="muted" tone="muted" align="center">Note</AppText>);
        const style = StyleSheet.flatten(screen.getByTestId("muted").props.style);
        expect(style.color).toBe("#8d959e");
        expect(style.textAlign).toBe("center");
    });
});
