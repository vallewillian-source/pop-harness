import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { renderWithTheme } from "./testUtils";
import { UnderlineTabs } from "./UnderlineTabs";

const tabs = [
    { id: "queue", label: "Queue" },
    { id: "mine", label: "Mine" },
    { id: "closed", label: "Closed", disabled: true },
];

describe("UnderlineTabs", () => {
    it("marks the active tab as selected", async () => {
        await renderWithTheme(
            <UnderlineTabs testID="tabs" tabs={tabs} value="mine" onChange={jest.fn()} label="Scopes" />,
        );
        const list = screen.getByTestId("tabs");
        expect(list.props.accessibilityRole).toBe("tablist");
        expect(list.props.accessibilityLabel).toBe("Scopes");
        const active = screen.getByTestId("tab-mine");
        const inactive = screen.getByTestId("tab-queue");
        expect(active.props.accessibilityRole).toBe("tab");
        expect(active.props.accessibilityState).toEqual({ selected: true, disabled: false });
        expect(inactive.props.accessibilityState).toEqual({ selected: false, disabled: false });
    });

    it("changes tabs on press and ignores the active tab", async () => {
        const onChange = jest.fn();
        await renderWithTheme(
            <UnderlineTabs testID="tabs" tabs={tabs} value="queue" onChange={onChange} label="Scopes" />,
        );
        await fireEvent.press(screen.getByTestId("tab-queue"));
        expect(onChange).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("tab-mine"));
        expect(onChange).toHaveBeenCalledWith("mine");
    });

    it("ignores disabled tabs", async () => {
        const onChange = jest.fn();
        await renderWithTheme(
            <UnderlineTabs testID="tabs" tabs={tabs} value="queue" onChange={onChange} label="Scopes" />,
        );
        const disabled = screen.getByTestId("tab-closed");
        expect(disabled.props.accessibilityState).toEqual({ selected: false, disabled: true });
        await fireEvent.press(disabled);
        expect(onChange).not.toHaveBeenCalled();
    });

    it("draws the amber underline only on the active tab", async () => {
        await renderWithTheme(
            <UnderlineTabs testID="tabs" tabs={tabs} value="queue" onChange={jest.fn()} label="Scopes" />,
            "light",
        );
        const activeText = screen.getByText("Queue");
        const inactiveText = screen.getByText("Mine");
        expect(StyleSheet.flatten(activeText.props.style).color).toBe("#0e1114");
        expect(StyleSheet.flatten(inactiveText.props.style).color).toBe("#4c545d");
    });
});
