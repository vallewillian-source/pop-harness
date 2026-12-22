import "./testMocks";
import { screen } from "@testing-library/react-native";
import { Surface } from "./Surface";
import { AppText } from "./AppText";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

describe("Surface", () => {
    it("renders the panel plane with the token background and no border", async () => {
        await renderWithTheme(
            <Surface testID="panel" tone="panel" padding="xl">
                <AppText>Content</AppText>
            </Surface>,
        );
        const node = screen.getByTestId("panel");
        const style = flattenedStyle(node.props.style);
        expect(style.backgroundColor).toBe("#151719");
        expect(style.padding).toBe(16);
        expect(style.borderRadius).toBe(14);
        expect(positiveBorderWidths(node.props.style)).toEqual([]);
        expect(outlineWidth(node.props.style)).toBe(0);
    });

    it("uses the recessed card token in light and supports tinted tones without borders", async () => {
        await renderWithTheme(
            <>
                <Surface testID="card" tone="card" />
                <Surface testID="danger" tone="danger" rounded="chip" />
            </>,
            "light",
        );
        const cardNode = screen.getByTestId("card");
        const card = flattenedStyle(cardNode.props.style);
        expect(card.backgroundColor).toBe("#c2cad2");
        expect(positiveBorderWidths(cardNode.props.style)).toEqual([]);
        const dangerNode = screen.getByTestId("danger");
        const danger = flattenedStyle(dangerNode.props.style);
        expect(danger.backgroundColor).toBe("#f0d9db");
        expect(danger.borderRadius).toBe(4);
        expect(positiveBorderWidths(dangerNode.props.style)).toEqual([]);
    });
});
