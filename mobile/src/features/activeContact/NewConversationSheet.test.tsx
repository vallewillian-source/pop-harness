jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { ApiError } from "@console/api/client";
import { setLocale, translate } from "../../i18n";
import { renderWithTheme } from "../../ui/testUtils";
import { NewConversationSheet, type NewConversationSheetProps } from "./NewConversationSheet";
import {
    DEPARTMENTS,
    ORG_ID,
    PEOPLE,
    deferred,
    existingCompany,
    existingPersonal,
    makeClient,
    preview,
    targetsResult,
} from "./testFixtures";

type RenderOverrides = Partial<NewConversationSheetProps>;

async function renderSheet(overrides: RenderOverrides = {}, mode: "dark" | "light" = "dark") {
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

async function waitForPicker(): Promise<void> {
    await waitFor(() =>
        expect(screen.getByTestId("active-contact-picker-new-number")).toBeTruthy(),
    );
}

async function typePhone(digits: string): Promise<void> {
    const input = () => screen.getByTestId("active-contact-phone-input");
    for (const digit of digits) {
        const current = String(input().props.value ?? "");
        await act(async () => {
            fireEvent.changeText(input(), `${current}${digit}`);
        });
    }
}

beforeEach(() => {
    setLocale("pt-BR");
});

afterAll(() => {
    setLocale("pt-BR");
});

describe("NewConversationSheet picker", () => {
    it("opens a bottom sheet with the picker groups, result count and disabled primary action", async () => {
        const { props } = await renderSheet();
        await waitForPicker();
        expect(screen.getByText(translate("activeContact.title"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-sheet-close")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-group-team")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-person-user:leo")).toBeTruthy();
        expect(screen.getByText("Leo Mendes")).toBeTruthy();
        expect(screen.getByText("Agent · Sales")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-group-org")).toBeTruthy();
        expect(screen.getByText(translate("activeContact.sectionOrgContacts"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-item-contact-ct_juliana")).toBeTruthy();
        expect(screen.getByText("Juliana Prado")).toBeTruthy();
        expect(screen.getByText("+55 11 98765-4321")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-group-int_whatsapp")).toBeTruthy();
        expect(screen.getByText("Ana Beatriz")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-count").props.children).toBe(
            translate("activeContact.resultsCountMany", { count: 5 }),
        );
        expect(screen.getByTestId("active-contact-target-hint")).toBeTruthy();
        expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
            disabled: true,
        });
        await fireEvent.press(screen.getByTestId("active-contact-sheet-close"));
        expect(props.onClose).toHaveBeenCalledTimes(1);
    });

    it("shows the searching status and skeletons while the target search runs", async () => {
        const pending = deferred<{ sections: ReturnType<typeof targetsResult>["sections"] }>();
        const listTargets = jest.fn(() => pending.promise);
        const client = makeClient({ listTargets: listTargets as never });
        await renderSheet({ client });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker")).toBeTruthy(),
        );
        expect(screen.getByTestId("active-contact-picker").props.accessibilityState).toMatchObject({
            busy: true,
        });
        expect(screen.getByTestId("active-contact-picker-skeleton-0")).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-status").props.role).toBe("status");
        expect(screen.getByText(translate("activeContact.loading"))).toBeTruthy();
        await act(async () => {
            pending.resolve({ sections: targetsResult().sections });
        });
        await waitForPicker();
    });

    it("shows the empty state and opens the new number form from its action", async () => {
        const client = makeClient({
            listTargets: jest.fn(async () => ({ sections: [] })) as never,
        });
        await renderSheet({ client, people: [] });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-empty")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.emptyTitle"))).toBeTruthy();
        expect(screen.getByText(translate("activeContact.emptyBody"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-count").props.children).toBe(
            translate("activeContact.resultsCountMany", { count: 0 }),
        );
        await fireEvent.press(screen.getByTestId("active-contact-picker-empty-action"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
    });

    it("shows a retryable error when the target search fails", async () => {
        const listTargets = jest
            .fn()
            .mockRejectedValueOnce(new ApiError(503, "unavailable", "down"))
            .mockResolvedValueOnce({ sections: targetsResult().sections });
        const client = makeClient({ listTargets: listTargets as never });
        await renderSheet({ client });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-error")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.errorTitle"))).toBeTruthy();
        expect(screen.getByText(translate("activeContact.errorBody"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-picker-retry"));
        await waitForPicker();
        expect(listTargets).toHaveBeenCalledTimes(2);
    });

    it("offers a phone-like query as a new number and prefills the masked field", async () => {
        await renderSheet();
        await waitForPicker();
        await act(async () => {
            fireEvent.changeText(
                screen.getByTestId("active-contact-target-search-input"),
                "11 91234-5678",
            );
        });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-phone-option")).toBeTruthy(),
        );
        expect(
            screen.getByText(
                translate("activeContact.usePhone", { phone: "+55 11 91234-5678" }),
            ),
        ).toBeTruthy();
        expect(screen.getByText(translate("activeContact.phoneQueryHint"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-picker-count").props.children).toBe(
            translate("activeContact.resultsCountOne", { count: 1 }),
        );
        await fireEvent.press(screen.getByTestId("active-contact-picker-phone-option"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        expect(screen.getByTestId("active-contact-phone-input").props.value).toBe(
            "(11) 91234-5678",
        );
        expect(screen.getByTestId("active-contact-target-select")).toBeTruthy();
        expect(screen.getByTestId("active-contact-country-select").props.accessibilityLabel).toContain(
            "Brazil",
        );
    });

    it("loads the next page of the picker and keeps the count announced", async () => {
        const client = makeClient();
        await renderSheet({ client });
        await waitForPicker();
        expect(screen.getByTestId("active-contact-picker-load-more")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-picker-load-more"));
        await waitFor(() =>
            expect(client.listTargets).toHaveBeenCalledWith(
                ORG_ID,
                expect.objectContaining({ cursor: "cursor_next", source: "int_whatsapp" }),
            ),
        );
    });
});

describe("NewConversationSheet new number form", () => {
    it("masks typing without checking WhatsApp, previews on blur and opens with the department assistant", async () => {
        const { client, props } = await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await typePhone("11912345678");
        expect(screen.getByTestId("active-contact-phone-input").props.value).toBe(
            "(11) 91234-5678",
        );
        expect(client.check).not.toHaveBeenCalled();
        await act(async () => {
            fireEvent(screen.getByTestId("active-contact-phone-input"), "blur");
        });
        await waitFor(() => expect(client.check).toHaveBeenCalledTimes(1));
        expect(client.check).toHaveBeenCalledWith(
            ORG_ID,
            {
                target: { kind: "phone", phone: "+5511912345678" },
                integration_id: null,
                destination: { kind: "personal" },
            },
            expect.objectContaining({ signal: expect.any(AbortSignal) }),
        );
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        expect(screen.getByText("My WhatsApp")).toBeTruthy();
        expect(screen.queryByTestId("active-contact-assistant-switch")).toBeNull();
        await fireEvent.press(screen.getByTestId("active-contact-destination-department"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-department-select")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-assistant-switch")).toBeTruthy(),
        );
        expect(screen.getByText("Sales Assistant")).toBeTruthy();
        expect(screen.getByTestId("active-contact-assistant-description").props.children).toBe(
            translate("activeContact.infoAssistant"),
        );
        await fireEvent.press(screen.getByTestId("active-contact-assistant-switch"));
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
        expect(client.open).toHaveBeenCalledWith(ORG_ID, {
            target: { kind: "phone", phone: "+5511912345678" },
            integration_id: "int_personal",
            destination: { kind: "department", department_id: "dep_sales" },
            existing: "reopen",
            with_assistant: true,
        });
        expect(props.onOpened).toHaveBeenCalledWith({
            kind: "conversation",
            conversationId: "conv_new",
            outcome: "created",
            personal: true,
        });
        expect(props.onClose).toHaveBeenCalledTimes(1);
    });

    it("shows the incomplete number error locally on blur without calling the provider", async () => {
        const client = makeClient();
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await typePhone("11912");
        await act(async () => {
            fireEvent(screen.getByTestId("active-contact-phone-input"), "blur");
        });
        await waitFor(() =>
            expect(screen.getByText(translate("activeContact.errorIncomplete"))).toBeTruthy(),
        );
        expect(client.check).not.toHaveBeenCalled();
        expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
            disabled: true,
        });
        await typePhone("345678");
        await waitFor(() =>
            expect(screen.queryByText(translate("activeContact.errorIncomplete"))).toBeNull(),
        );
        await act(async () => {
            fireEvent(screen.getByTestId("active-contact-phone-input"), "blur");
        });
        await waitFor(() => expect(client.check).toHaveBeenCalledTimes(1));
    });

    it("switches the country and mask when an international number is pasted", async () => {
        await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await act(async () => {
            fireEvent.changeText(
                screen.getByTestId("active-contact-phone-input"),
                "+1 (415) 555-0100",
            );
        });
        expect(screen.getByTestId("active-contact-phone-input").props.value).toBe(
            "+1 (415) 555-0100".replace("+1 ", ""),
        );
        expect(screen.getByTestId("active-contact-country-select").props.accessibilityLabel).toContain(
            "United States",
        );
    });

    it("shows the line and destination fields for a selected contact without a number field", async () => {
        await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-field-phone")).toBeNull();
        expect(screen.getByTestId("active-contact-selected-target")).toBeTruthy();
        expect(screen.getByTestId("active-contact-field-destination")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-change-target"));
        await waitForPicker();
    });

    it("lets the person pick another line and sends it on submit", async () => {
        const { client } = await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-line-select"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-int_company")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-line-int_company"));
        await waitFor(() =>
            expect(client.check).toHaveBeenCalledWith(
                ORG_ID,
                expect.objectContaining({ integration_id: "int_company" }),
                expect.anything(),
            ),
        );
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(client.open).toHaveBeenCalledWith(
                ORG_ID,
                expect.objectContaining({ integration_id: "int_company" }),
            ),
        );
    });
});

describe("NewConversationSheet existing conversation", () => {
    it("shows the company card, takeover hint and reopens with the expected version", async () => {
        const check = jest.fn(async () =>
            preview({ existing: existingCompany(), suggested: "reopen" }),
        );
        const client = makeClient({ check: check as never });
        const { props } = await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-existing-card")).toBeTruthy(),
        );
        expect(screen.getByText("Sales")).toBeTruthy();
        expect(screen.getByText(translate("activeContact.statusOpen"))).toBeTruthy();
        expect(
            screen.getByText(
                translate("activeContact.takeoverHint", {
                    name: "Leo Mendes",
                    shortName: "Leo",
                }),
            ),
        ).toBeTruthy();
        expect(screen.getByText(translate("activeContact.takeover"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-separate-hint")).toBeTruthy();
        expect(screen.queryByTestId("active-contact-primary")).toBeNull();
        await fireEvent.press(screen.getByTestId("active-contact-existing-primary"));
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
        expect(client.open).toHaveBeenCalledWith(ORG_ID, {
            target: { kind: "contact", id: "ct_juliana" },
            integration_id: "int_personal",
            destination: { kind: "personal" },
            existing: "reopen",
            with_assistant: false,
            expected_version: 7,
        });
    });

    it("opens a separate personal conversation without the existing history", async () => {
        const check = jest.fn(async () =>
            preview({ existing: existingCompany(), suggested: "reopen" }),
        );
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-existing-separate")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-existing-separate"));
        await waitFor(() => expect(client.open).toHaveBeenCalledTimes(1));
        const body = (client.open as jest.Mock).mock.calls[0][1] as Record<string, unknown>;
        expect(body["existing"]).toBe("separate");
        expect(body["expected_version"]).toBeUndefined();
    });

    it("shows a closed company conversation with the reopen action", async () => {
        const check = jest.fn(async () =>
            preview({
                existing: existingCompany({
                    status: "closed",
                    attended_by: null,
                }),
            }),
        );
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-existing-card")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.statusClosed"))).toBeTruthy();
        expect(
            screen.getByText(
                translate("activeContact.reopenAndTakeover", { department: "Sales" }),
            ),
        ).toBeTruthy();
        expect(screen.queryByTestId("active-contact-takeover-hint")).toBeNull();
    });

    it("shows the personal scope card with the Personal tag and no separate option", async () => {
        const check = jest.fn(async () => preview({ existing: existingPersonal() }));
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-existing-card")).toBeTruthy(),
        );
        expect(screen.getByTestId("active-contact-personal-tag")).toBeTruthy();
        expect(screen.getByText(translate("activeContact.personalTag"))).toBeTruthy();
        expect(screen.queryByTestId("active-contact-existing-separate")).toBeNull();
        expect(screen.queryByTestId("active-contact-takeover-hint")).toBeNull();
        expect(screen.getByText(translate("activeContact.open"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-existing-primary"));
        await waitFor(() => expect(client.open).toHaveBeenCalledTimes(1));
        expect(client.open).toHaveBeenCalledWith(ORG_ID, {
            target: { kind: "contact", id: "ct_juliana" },
            integration_id: "int_personal",
            destination: { kind: "personal" },
            existing: "reopen",
            with_assistant: false,
            expected_version: 3,
        });
    });

    it("updates the card and asks for a new confirmation after the conversation changes", async () => {
        const changed = existingCompany({
            version: 9,
            department: { id: "dep_support", name: "Support" },
            attended_by: { kind: "agent", name: "Sales Assistant" },
        });
        const open = jest
            .fn()
            .mockRejectedValueOnce(
                new ApiError(409, "conversation_changed", "changed", { existing: changed }),
            )
            .mockResolvedValueOnce({
                conversation_id: "conv_existing",
                outcome: "reopened",
                personal: false,
            });
        const check = jest.fn(async () => preview({ existing: existingCompany() }));
        const client = makeClient({ check: check as never, open: open as never });
        const { props } = await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-existing-card")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-existing-primary"));
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-banner-conversation_changed"),
            ).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.existingChangedTitle"))).toBeTruthy();
        expect(screen.getByText(translate("activeContact.existingChangedBody"))).toBeTruthy();
        expect(screen.getByText("Support")).toBeTruthy();
        expect(
            screen.getByText(
                translate("activeContact.takeoverHintAssistant", { name: "Sales Assistant" }),
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-existing-primary"));
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
        expect(open).toHaveBeenCalledTimes(2);
        expect(open.mock.calls[1][1]).toMatchObject({ expected_version: 9 });
        expect(props.onOpened).toHaveBeenCalledWith({
            kind: "conversation",
            conversationId: "conv_existing",
            outcome: "reopened",
            personal: false,
        });
    });
});

describe("NewConversationSheet without active contact capability", () => {
    it("shows only colleagues, skips the target search and opens the internal chat", async () => {
        const listTargets = jest.fn(async () => ({ sections: [] }));
        const { client, props } = await renderSheet({
            activeContactAvailable: false,
            client: makeClient({ listTargets: listTargets as never }),
        });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-person-user:leo")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-picker-new-number")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-org")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-team")).toBeTruthy();
        expect(listTargets).not.toHaveBeenCalled();
        expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
            disabled: true,
        });

        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:leo"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-colleague-info")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
        expect(client.openInternal).toHaveBeenCalledWith(ORG_ID, {
            participant_ids: ["user:leo"],
        });
        expect(client.check).not.toHaveBeenCalled();
        expect(client.open).not.toHaveBeenCalled();
        expect(props.onOpened).toHaveBeenCalledWith({
            kind: "internal",
            conversationId: "conv_internal",
        });
    });

    it("ignores an initial contact selection and keeps only colleagues", async () => {
        const { client } = await renderSheet({
            activeContactAvailable: false,
            initialSelection: {
                kind: "contact",
                id: "ct_juliana",
                name: "Juliana Prado",
                phone: "+5511987654321",
            },
        });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-person-user:leo")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-existing-card")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-item-contact-ct_juliana")).toBeNull();
        expect(client.check).not.toHaveBeenCalled();
    });
});

describe("NewConversationSheet colleague", () => {
    it("opens the internal chat with a colleague and hides number, line and destination", async () => {
        const { client, props } = await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:leo"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-colleague-info")).toBeTruthy(),
        );
        expect(client.check).not.toHaveBeenCalled();
        expect(screen.getByText("Leo Mendes")).toBeTruthy();
        expect(screen.getByText("Agent · Sales")).toBeTruthy();
        expect(
            screen.getByText(translate("activeContact.colleagueBody", { name: "Leo Mendes" })),
        ).toBeTruthy();
        expect(screen.queryByText(translate("activeContact.colleagueExisting"))).toBeNull();
        expect(screen.queryByTestId("active-contact-field-phone")).toBeNull();
        expect(screen.queryByTestId("active-contact-field-line")).toBeNull();
        expect(screen.queryByTestId("active-contact-field-destination")).toBeNull();
        expect(screen.queryByTestId("active-contact-field-assistant")).toBeNull();
        expect(screen.getByText(translate("activeContact.colleagueOpen"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
        expect(client.openInternal).toHaveBeenCalledWith(ORG_ID, {
            participant_ids: ["user:leo"],
        });
        expect(client.open).not.toHaveBeenCalled();
        expect(client.check).not.toHaveBeenCalled();
        expect(props.onOpened).toHaveBeenCalledWith({
            kind: "internal",
            conversationId: "conv_internal",
        });
        expect(props.onClose).toHaveBeenCalledTimes(1);
    });

    it("notes an existing direct conversation and lets the person change the colleague", async () => {
        await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:bia"));
        await waitFor(() =>
            expect(screen.getByText(translate("activeContact.colleagueExisting"))).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-change-target"));
        await waitForPicker();
        expect(screen.queryByTestId("active-contact-colleague-info")).toBeNull();
    });
});
