import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { AppText } from "./AppText";
import { Screen } from "./Screen";
import { UnderlineTabs } from "./UnderlineTabs";
import { renderWithTheme } from "./testUtils";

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
});
