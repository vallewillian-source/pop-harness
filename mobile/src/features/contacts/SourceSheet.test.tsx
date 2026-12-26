jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { ContactSource } from "@console/api/contacts";
import { I18nProvider, setLocale } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { SourceSheet } from "./SourceSheet";

const SOURCES: ContactSource[] = [
    {
        integration_id: "int_shop",
        label: "Fictional Shop",
        kind: "whatsapp",
        personal: false,
        status: "active",
        connection_state: "connected",
    },
    {
        integration_id: "int_personal",
        label: "Personal line",
        kind: "whatsapp",
        personal: true,
        status: "active",
        connection_state: "connected",
    },
];

function wrap(ui: React.ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("SourceSheet", () => {
    it("lists the organization first, then each channel, with personal lines labeled", async () => {
        const onSelect = jest.fn();
        const onClose = jest.fn();
        await wrap(
            <SourceSheet
                visible
                onClose={onClose}
                sources={SOURCES}
                selected="int_shop"
                onSelect={onSelect}
            />,
        );
        expect(screen.getByText("Origin")).toBeTruthy();
        expect(screen.getByTestId("source-option-org").props.accessibilityLabel).toBe(
            "Organization contacts",
        );
        expect(screen.getByTestId("source-option-int_shop").props.accessibilityLabel).toBe(
            "Fictional Shop",
        );
        expect(screen.getByTestId("source-option-int_personal").props.accessibilityLabel).toBe(
            "My WhatsApp",
        );
        expect(screen.getByTestId("source-option-int_shop").props.accessibilityState).toEqual({
            selected: true,
            disabled: false,
        });
        expect(screen.getByTestId("source-option-org").props.accessibilityState).toEqual({
            selected: false,
            disabled: false,
        });
        const tree = JSON.stringify(screen.toJSON());
        expect(tree.indexOf("source-option-org")).toBeLessThan(
            tree.indexOf("source-option-int_shop"),
        );
        expect(tree.indexOf("source-option-int_shop")).toBeLessThan(
            tree.indexOf("source-option-int_personal"),
        );
    });

    it("selects the organization and closes the sheet", async () => {
        const onSelect = jest.fn();
        const onClose = jest.fn();
        await wrap(
            <SourceSheet
                visible
                onClose={onClose}
                sources={SOURCES}
                selected="int_shop"
                onSelect={onSelect}
            />,
        );
        await fireEvent.press(screen.getByTestId("source-option-org"));
        expect(onSelect).toHaveBeenCalledWith(null);
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("selects a channel and closes the sheet", async () => {
        const onSelect = jest.fn();
        const onClose = jest.fn();
        await wrap(
            <SourceSheet
                visible
                onClose={onClose}
                sources={SOURCES}
                selected={null}
                onSelect={onSelect}
            />,
        );
        await fireEvent.press(screen.getByTestId("source-option-int_personal"));
        expect(onSelect).toHaveBeenCalledWith("int_personal");
        expect(onClose).toHaveBeenCalledTimes(1);
    });
});
