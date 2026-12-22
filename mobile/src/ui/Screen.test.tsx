import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { AppText } from "./AppText";
import { Screen } from "./Screen";
import { UnderlineTabs } from "./UnderlineTabs";
import { renderWithTheme } from "./testUtils";

const INSETS = {
    gestures: { top: 44, right: 0, bottom: 24, left: 0 },
    threeButton: { top: 24, right: 0, bottom: 48, left: 0 },
    sideCutout: { top: 24, right: 0, bottom: 16, left: 40 },
    zero: { top: 0, right: 0, bottom: 0, left: 0 },
};

describe("Screen", () => {
    it("renders a main landmark with header, tabs, content and footer", async () => {
        const onBack = jest.fn();
        await renderWithTheme(
            <Screen
                testID="screen"
                eyebrow="Dev gallery"
                title="UI primitives"
                description="Every component in one column"
                onBack={onBack}
                backLabel="Go back"
                headerRight={<AppText>Mode</AppText>}
                tabs={
                    <UnderlineTabs
                        tabs={[
                            { id: "one", label: "One" },
                            { id: "two", label: "Two" },
                        ]}
                        value="one"
                        onChange={jest.fn()}
                        label="Sections"
                    />
                }
                footer={<AppText>Footer</AppText>}
            >
                <AppText>Body</AppText>
            </Screen>,
        );
        const root = screen.getByTestId("screen");
        expect(root.props.role).toBe("main");
        expect(StyleSheet.flatten(root.props.style).backgroundColor).toBe("#151719");
        expect(screen.getByText("Dev gallery")).toBeTruthy();
        expect(screen.getByRole("header").props.children).toBe("UI primitives");
        expect(screen.getByText("Every component in one column")).toBeTruthy();
        expect(screen.getByText("Body")).toBeTruthy();
        expect(screen.getByText("Footer")).toBeTruthy();
        expect(screen.getByTestId("screen-scroll")).toBeTruthy();
        const back = screen.getByTestId("screen-back");
        expect(back.props.accessibilityLabel).toBe("Go back");
        await fireEvent.press(back);
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("supports a non-scrolling single column in the light theme", async () => {
        await renderWithTheme(
            <Screen testID="screen" scroll={false} padded={false}>
                <AppText>Body</AppText>
            </Screen>,
            "light",
        );
        const root = screen.getByTestId("screen");
        expect(StyleSheet.flatten(root.props.style).backgroundColor).toBe("#ced5dc");
        expect(screen.getByTestId("screen-content")).toBeTruthy();
        expect(screen.queryByTestId("screen-scroll")).toBeNull();
        expect(StyleSheet.flatten(screen.getByTestId("screen-content").props.style).paddingHorizontal).toBe(0);
    });

    it.each(Object.entries(INSETS))(
        "reserves every inset edge exactly once for %s",
        async (_name, insets) => {
            await renderWithTheme(
                <SafeAreaInsetsContext.Provider value={insets}>
                    <Screen testID="screen" title="Title" headerRight={<AppText>Mode</AppText>}>
                        <AppText>Body</AppText>
                    </Screen>
                </SafeAreaInsetsContext.Provider>,
            );
            const root = StyleSheet.flatten(screen.getByTestId("screen").props.style);
            expect(root.paddingTop).toBe(insets.top);
            expect(root.paddingRight).toBe(insets.right);
            expect(root.paddingBottom).toBe(insets.bottom);
            expect(root.paddingLeft).toBe(insets.left);
            const content = StyleSheet.flatten(screen.getByTestId("screen-scroll").props.contentContainerStyle);
            expect(content.paddingHorizontal).toBe(16);
            expect(content.paddingTop).toBeUndefined();
            expect(content.paddingBottom).toBe(16);
        },
    );
});
