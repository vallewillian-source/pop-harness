import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { renderWithTheme } from "../../ui/testUtils";
import { NewConversationSheet, type NewConversationSheetProps } from "./NewConversationSheet";
import { DEPARTMENTS, ORG_ID, PEOPLE, makeClient } from "./testFixtures";

export async function renderSheet(
    overrides: Partial<NewConversationSheetProps> = {},
    mode: "dark" | "light" = "dark",
) {
    const client = overrides.client ?? makeClient();
    const props: NewConversationSheetProps = {
        visible: true,
        orgId: ORG_ID,
        onClose: jest.fn(),
        onOpened: jest.fn(),
        people: PEOPLE,
        departments: DEPARTMENTS,
        client,
        debounceMs: 0,
        ...overrides,
    };
    const view = await renderWithTheme(<NewConversationSheet {...props} />, mode);
    return { view, props, client };
}

export async function waitForPicker(): Promise<void> {
    await waitFor(() =>
        expect(screen.getByTestId("active-contact-picker-new-number")).toBeTruthy(),
    );
}

export async function typePhone(digits: string): Promise<void> {
    const input = () => screen.getByTestId("active-contact-phone-input");
    for (const digit of digits) {
        const current = String(input().props.value ?? "");
        await act(async () => {
            fireEvent.changeText(input(), `${current}${digit}`);
        });
    }
}

type InstanceLike = {
    queryAll: (predicate: (node: { props: Record<string, unknown> }) => boolean) => Array<{
        props: Record<string, unknown>;
    }>;
};

export async function pressBack(view: { container: InstanceLike }): Promise<void> {
    const modal = view.container.queryAll(
        (node) => typeof node.props["onRequestClose"] === "function",
    )[0];
    await act(async () => {
        const close = modal?.props["onRequestClose"] as (() => void) | undefined;
        close?.();
    });
}
