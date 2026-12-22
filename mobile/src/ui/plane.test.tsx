import "./testMocks";
import { screen } from "@testing-library/react-native";
import { controlBackground, usePlane } from "../theme";
import { AppText } from "./AppText";
import { Card } from "./Card";
import { Sheet } from "./Sheet";
import { Surface, type SurfaceTone } from "./Surface";
import { renderWithTheme } from "./testUtils";

function PlaneProbe({ testID }: { testID: string }) {
    const plane = usePlane();
    return <AppText testID={testID}>{plane}</AppText>;
}

describe("plane context", () => {
    it("defaults to the background plane", async () => {
        await renderWithTheme(<PlaneProbe testID="probe" />);
        expect(screen.getByTestId("probe").props.children).toBe("background");
    });

    it.each<SurfaceTone>(["card", "raised", "glass"])(
        "marks a %s surface as the card plane",
        async (tone) => {
            await renderWithTheme(
                <Surface tone={tone}>
                    <PlaneProbe testID="probe" />
                </Surface>,
            );
            expect(screen.getByTestId("probe").props.children).toBe("card");
        },
    );

    it.each<SurfaceTone>(["canvas", "panel", "info", "danger", "success", "warn"])(
        "keeps a %s surface on the background plane",
        async (tone) => {
            await renderWithTheme(
                <Surface tone={tone}>
                    <PlaneProbe testID="probe" />
                </Surface>,
            );
            expect(screen.getByTestId("probe").props.children).toBe("background");
        },
    );

    it("marks a card as the card plane", async () => {
        await renderWithTheme(
            <Card>
                <PlaneProbe testID="probe" />
            </Card>,
        );
        expect(screen.getByTestId("probe").props.children).toBe("card");
    });

    it("marks a sheet as the card plane", async () => {
        await renderWithTheme(
            <Sheet visible onClose={jest.fn()} title="Filters" testID="sheet">
                <PlaneProbe testID="probe" />
            </Sheet>,
        );
        expect(screen.getByTestId("probe").props.children).toBe("card");
    });

    it("resets the plane when a background surface sits inside a card", async () => {
        await renderWithTheme(
            <Card>
                <Surface tone="panel">
                    <PlaneProbe testID="probe" />
                </Surface>
            </Card>,
        );
        expect(screen.getByTestId("probe").props.children).toBe("background");
    });

    it.each([
        ["dark", "background", "rest", "#212529"],
        ["dark", "background", "active", "#2a2f34"],
        ["dark", "card", "rest", "#2a2f34"],
        ["dark", "card", "active", "#35393e"],
        ["light", "background", "rest", "#c2cad2"],
        ["light", "background", "active", "#bbc3cc"],
        ["light", "card", "rest", "#ced5dc"],
        ["light", "card", "active", "#bbc3cc"],
    ] as const)(
        "returns the control background for %s %s %s",
        (mode, plane, state, expected) => {
            expect(controlBackground(plane, mode, state)).toBe(expected);
        },
    );
});
