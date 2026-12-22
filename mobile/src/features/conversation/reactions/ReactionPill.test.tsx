jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { ReactionGroup } from "@console/api/conversation";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { ReactionPill } from "./ReactionPill";

function group(emoji: string, count: number, own = false): ReactionGroup {
    return {
        emoji,
        count,
        reactors: own ? [{ kind: "account", name: "Operator" }] : [{ kind: "participant" }],
    };
}

async function renderPill(groups: ReactionGroup[]) {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ReactionPill testID="pill" groups={groups} />
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("ReactionPill", () => {
    it("shows up to three groups, the hidden count and the total", async () => {
        await renderPill([
            group("👍", 1, true),
            group("❤️", 2),
            group("😂", 1),
            group("😮", 1),
        ]);
        const pill = screen.getByTestId("pill");
        expect(positiveBorderWidths(pill.props.style)).toEqual([]);
        expect(flattenedStyle(pill.props.style).backgroundColor).toBe(
            darkTokens.popSurfaceCard,
        );
        expect(pill.props.accessibilityLabel).toBe(
            "5 reactions: 👍 1, ❤️ 2, 😂 1, 😮 1. Open reactions",
        );
        expect(screen.getByText("👍 1")).toBeTruthy();
        expect(screen.getByText("❤️ 2")).toBeTruthy();
        expect(screen.getByText("😂 1")).toBeTruthy();
        expect(screen.queryByText("😮 1")).toBeNull();
        expect(screen.getByText("+1")).toBeTruthy();
        expect(screen.getByText("5 reactions")).toBeTruthy();
    });

    it("hides the total when a single emoji has reactions", async () => {
        await renderPill([group("👍", 1)]);
        expect(screen.getByText("👍 1")).toBeTruthy();
        expect(screen.queryByText(/reactions$/)).toBeNull();
        await fireEvent.press(screen.getByTestId("pill"));
        expect(screen.getByTestId("pill")).toBeTruthy();
    });

    it("renders nothing without reactions", async () => {
        const view = await renderPill([]);
        expect(screen.queryByTestId("pill")).toBeNull();
        expect(view.toJSON()).toBeNull();
    });
});
