import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { AppText } from "./AppText";
import { Button } from "./Button";
import { Sheet } from "./Sheet";
import { renderWithTheme } from "./testUtils";

describe("Sheet", () => {
    it("renders nothing while closed", async () => {
        await renderWithTheme(
            <Sheet visible={false} onClose={jest.fn()} title="Filters" testID="sheet">
                <AppText>Body</AppText>
            </Sheet>,
        );
        expect(screen.queryByTestId("sheet")).toBeNull();
        expect(screen.queryByText("Filters")).toBeNull();
    });

    it("renders a dialog with title, description, content and footer", async () => {
        await renderWithTheme(
            <Sheet
                visible
                onClose={jest.fn()}
                title="Filters"
                description="Narrow the conversation list"
                testID="sheet"
                footer={<Button variant="primary">Apply</Button>}
            >
                <AppText>Body</AppText>
            </Sheet>,
        );
        const dialog = screen.getByTestId("sheet");
        expect(dialog.props.role).toBe("dialog");
        expect(dialog.props["aria-modal"]).toBe(true);
        expect(dialog.props.accessibilityViewIsModal).toBe(true);
        expect(screen.getByText("Filters")).toBeTruthy();
        expect(screen.getByText("Narrow the conversation list")).toBeTruthy();
        expect(screen.getByText("Body")).toBeTruthy();
        expect(screen.getByText("Apply")).toBeTruthy();
    });

    it("closes from the close button with its accessible label", async () => {
        const onClose = jest.fn();
        await renderWithTheme(
            <Sheet
                visible
                onClose={onClose}
                title="Filters"
                closeLabel="Close filters"
                testID="sheet"
            />,
        );
        const close = screen.getByTestId("sheet-close");
        expect(close.props.accessibilityLabel).toBe("Close filters");
        await fireEvent.press(close);
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("closes from the backdrop press", async () => {
        const onClose = jest.fn();
        await renderWithTheme(
            <Sheet visible onClose={onClose} title="Filters" testID="sheet" />,
            "light",
        );
        await fireEvent.press(screen.getByTestId("sheet-backdrop", { includeHiddenElements: true }));
        expect(onClose).toHaveBeenCalledTimes(1);
    });
});
