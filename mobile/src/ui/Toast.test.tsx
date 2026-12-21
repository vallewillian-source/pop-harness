import "./testMocks";
import { act, fireEvent, screen } from "@testing-library/react-native";
import { Toast } from "./Toast";
import { renderWithTheme } from "./testUtils";

describe("Toast", () => {
    it("announces info and success as status with title and description", async () => {
        await renderWithTheme(
            <Toast testID="toast" tone="success" title="Saved" description="Changes are live" />,
        );
        const node = screen.getByTestId("toast");
        expect(node.props.role).toBe("status");
        expect(node.props.accessibilityLiveRegion).toBe("polite");
        expect(screen.getByText("Saved")).toBeTruthy();
        expect(screen.getByText("Changes are live")).toBeTruthy();
    });

    it("announces error tones as alerts", async () => {
        await renderWithTheme(<Toast testID="toast" tone="danger" title="Failed to send" />, "light");
        const node = screen.getByTestId("toast");
        expect(node.props.role).toBe("alert");
        expect(node.props.accessibilityLiveRegion).toBe("assertive");
    });

    it("dismisses from the labelled button and runs the action", async () => {
        const onDismiss = jest.fn();
        const onAction = jest.fn();
        await renderWithTheme(
            <Toast
                testID="toast"
                title="Offline"
                actionLabel="Retry"
                onAction={onAction}
                onDismiss={onDismiss}
                dismissLabel="Close notice"
                duration={0}
            />,
        );
        const dismiss = screen.getByTestId("toast-dismiss");
        expect(dismiss.props.accessibilityLabel).toBe("Close notice");
        await fireEvent.press(screen.getByText("Retry"));
        expect(onAction).toHaveBeenCalledTimes(1);
        expect(onDismiss).toHaveBeenCalledTimes(1);
        await fireEvent.press(dismiss);
        expect(onDismiss).toHaveBeenCalledTimes(2);
    });

    it("auto-dismisses after the duration", async () => {
        jest.useFakeTimers();
        try {
            const onDismiss = jest.fn();
            await renderWithTheme(
                <Toast testID="toast" title="Saved" onDismiss={onDismiss} duration={1000} />,
            );
            await act(async () => {
                jest.advanceTimersByTime(1000);
            });
            expect(onDismiss).toHaveBeenCalledTimes(1);
        } finally {
            jest.useRealTimers();
        }
    });
});
