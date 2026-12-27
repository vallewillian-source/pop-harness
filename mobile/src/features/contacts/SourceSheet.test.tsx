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
        primary_identifier: "5511912345678",
        owner_kind: "agent",
        owner_display_name: "Sam",
        status: "active",
        connection_state: "connected",
    },
    {
        integration_id: "int_personal",
        label: "Personal line",
        kind: "whatsapp",
        personal: true,
        owner_kind: "member",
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
        expect(screen.getByText("Choose a contact source")).toBeTruthy();
        expect(screen.getByTestId("source-option-org").props.accessibilityLabel).toBe(
            "Organization contacts",
        );
        expect(screen.getByTestId("source-option-int_shop").props.accessibilityLabel).toBe(
            "WhatsApp, +55 (11) 91234-5678, Fictional Shop, Assistant · Sam, Connected",
        );
        expect(screen.getByTestId("source-option-int_personal").props.accessibilityLabel).toBe(
            "WhatsApp, My WhatsApp, Internal user, Connected",
        );
        expect(screen.getByTestId("source-option-int_shop").props.accessibilityState).toEqual({
            selected: true,
            disabled: false,
        });
        expect(screen.getByTestId("source-option-org").props.accessibilityState).toEqual({
            selected: false,
            disabled: false,
        });
        expect(screen.getByText("Organization")).toBeTruthy();
        expect(screen.getByText("Channels")).toBeTruthy();
        expect(screen.queryByText("Personal line")).toBeNull();
        expect(screen.getByText("+55 (11) 91234-5678")).toBeTruthy();
        const tree = JSON.stringify(screen.toJSON());
        expect(tree.indexOf("source-option-org")).toBeLessThan(
            tree.indexOf("source-option-int_shop"),
        );
        expect(tree.indexOf("source-option-int_shop")).toBeLessThan(
            tree.indexOf("source-option-int_personal"),
        );
    });

    it("uses translated fallbacks without exposing a channel id", async () => {
        await wrap(
            <SourceSheet
                visible
                onClose={jest.fn()}
                sources={[{ ...SOURCES[0]!, kind: "future", label: "", primary_identifier: null,
                    owner_kind: null, owner_display_name: null, connection_state: "unknown" }]}
                selected={null}
                onSelect={jest.fn()}
            />,
        );
        expect(screen.getByTestId("source-option-int_shop").props.accessibilityLabel).toBe(
            "Channel, Identifier unavailable, Owner unavailable, Connection status unavailable",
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
