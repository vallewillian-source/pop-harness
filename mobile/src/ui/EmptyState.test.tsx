import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Button } from "./Button";
import { EmptyState } from "./EmptyState";
import { renderWithTheme } from "./testUtils";

describe("EmptyState", () => {
    it("renders an empty invitation with one primary action", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <EmptyState
                testID="empty"
                title="No conversations yet"
                description="New arrivals show up here."
                action={<Button variant="primary" onPress={onPress}>See channels</Button>}
            />,
        );
        expect(screen.getByText("No conversations yet")).toBeTruthy();
        expect(screen.getByText("New arrivals show up here.")).toBeTruthy();
        const tile = StyleSheet.flatten(screen.getByTestId("empty-tile").props.style);
        expect(tile.width).toBe(48);
        expect(tile.borderRadius).toBe(12);
        await fireEvent.press(screen.getByText("See channels"));
        expect(onPress).toHaveBeenCalledTimes(1);
    });

    it("renders an error state with the danger tile and alert role", async () => {
        await renderWithTheme(
            <EmptyState
                testID="error"
                tone="error"
                title="Could not load"
                description="Check the connection and try again."
                action={<Button variant="subtle">Try again</Button>}
            />,
            "light",
        );
        const node = screen.getByTestId("error");
        expect(node.props.role).toBe("alert");
        expect(StyleSheet.flatten(screen.getByTestId("error-tile").props.style).backgroundColor).toBe(
            "#f0d9db",
        );
        expect(screen.getByText("Try again")).toBeTruthy();
    });
});
