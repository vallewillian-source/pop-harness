jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { ApiError } from "@console/api/client";
import { setLocale, translate } from "../../i18n";
import { setFocusModality } from "../../ui/focus";
import { makeClient, preview } from "./testFixtures";
import { pressBack, renderSheet, typePhone, waitForPicker } from "./testRender";

beforeEach(() => {
    setLocale("pt-BR");
});

afterAll(() => {
    setFocusModality("pointer");
    setLocale("pt-BR");
});

async function openPhonePreview(
    check: jest.Mock,
): Promise<{ client: ReturnType<typeof makeClient> }> {
    const client = makeClient({ check: check as never });
    await renderSheet({ client });
    await waitForPicker();
    await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
    await waitFor(() =>
        expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
    );
    await typePhone("11912345678");
    await act(async () => {
        fireEvent(screen.getByTestId("active-contact-phone-input"), "blur");
    });
    return { client };
}

describe("NewConversationSheet number errors", () => {
    it("marks the number field invalid when the provider says it is not on WhatsApp", async () => {
        const check = jest.fn(async () => {
            throw new ApiError(409, "not_on_channel", "not on WhatsApp");
        });
        await openPhonePreview(check);
        await waitFor(() =>
            expect(screen.getByText(translate("activeContact.errorNotOnWhatsApp"))).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-banner-not_on_channel")).toBeNull();
        expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
            disabled: false,
        });
    });

    it("shows the unavailable warning with a retry that keeps the number", async () => {
        const check = jest
            .fn()
            .mockRejectedValueOnce(new ApiError(503, "channel_check_failed", "failed"))
            .mockResolvedValueOnce(preview());
        await openPhonePreview(check);
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-banner-channel_check_failed"),
            ).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.errorCheckUnavailable"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-phone-input").props.value).toBe(
            "(11) 91234-5678",
        );
        await fireEvent.press(
            screen.getByTestId("active-contact-banner-channel_check_failed-action"),
        );
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        expect(check).toHaveBeenCalledTimes(2);
    });

    it("shows the rate limited warning and keeps the number", async () => {
        const check = jest.fn(async () => {
            throw new ApiError(429, "rate_limited", "slow down");
        });
        await openPhonePreview(check);
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-banner-rate_limited")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.errorRateLimited"))).toBeTruthy();
        expect(screen.getByTestId("active-contact-phone-input").props.value).toBe(
            "(11) 91234-5678",
        );
    });
});

describe("NewConversationSheet error copy", () => {
    it.each([
        {
            name: "forbidden",
            error: new ApiError(403, "forbidden", "forbidden"),
            testID: "active-contact-banner-forbidden",
            key: "activeContact.errorForbidden",
        },
        {
            name: "actor required",
            error: new ApiError(403, "actor_required", "actor"),
            testID: "active-contact-banner-actor_required",
            key: "activeContact.errorActorRequired",
        },
        {
            name: "not found",
            error: new ApiError(404, "not_found", "missing"),
            testID: "active-contact-banner-not_found",
            key: "activeContact.errorNotFound",
        },
        {
            name: "assistant unavailable",
            error: new ApiError(409, "assistant_unavailable", "assistant"),
            testID: "active-contact-banner-assistant_unavailable",
            key: "activeContact.errorAssistantUnavailable",
        },
    ])("maps $name to its localized banner", async ({ error, testID, key }) => {
        const check = jest.fn(async () => {
            throw error;
        });
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() => expect(screen.getByTestId(testID)).toBeTruthy());
        expect(screen.getByText(translate(key))).toBeTruthy();
    });

    it("maps an unexpected open failure to the generic error banner", async () => {
        const open = jest.fn(async () => {
            throw new ApiError(500, "boom", "unexpected");
        });
        const client = makeClient({ open: open as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-banner-generic")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.errorGeneric"))).toBeTruthy();
    });

    it("explains a disconnected line and offers another line when one exists", async () => {
        const open = jest.fn(async () => {
            throw new ApiError(409, "channel_disconnected", "offline", {
                integration_id: "int_personal",
            });
        });
        const client = makeClient({ open: open as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-banner-channel_disconnected"),
            ).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.errorLineDisconnected"))).toBeTruthy();
        await fireEvent.press(
            screen.getByTestId("active-contact-banner-channel_disconnected-action"),
        );
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-list")).toBeTruthy(),
        );
    });

    it("hides the choose another line action when only one line exists", async () => {
        const check = jest.fn(async () =>
            preview({
                channels: [
                    {
                        integration_id: "int_only",
                        label: "Only line",
                        personal_line: false,
                        selected: true,
                    },
                ],
            }),
        );
        const open = jest.fn(async () => {
            throw new ApiError(409, "channel_disconnected", "offline", {
                integration_id: "int_only",
            });
        });
        const client = makeClient({ check: check as never, open: open as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-banner-channel_disconnected"),
            ).toBeTruthy(),
        );
        expect(
            screen.queryByTestId("active-contact-banner-channel_disconnected-action"),
        ).toBeNull();
    });

    it("explains when no line is compatible and opens Channels when allowed", async () => {
        const check = jest.fn(async () => {
            throw new ApiError(409, "not_compatible", "no line");
        });
        const onOpenChannels = jest.fn();
        const client = makeClient({ check: check as never });
        await renderSheet({
            client,
            canConfigureChannels: true,
            onOpenChannels,
        });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-error-block")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.noLineTitle"))).toBeTruthy();
        expect(screen.getByText(translate("activeContact.noLineBody"))).toBeTruthy();
        const primary = screen.getByTestId("active-contact-primary");
        expect(primary.props.accessibilityLabel).toBe(translate("activeContact.openChannels"));
        await fireEvent.press(primary);
        expect(onOpenChannels).toHaveBeenCalledTimes(1);
    });

    it("asks an administrator to connect WhatsApp when the person cannot configure channels", async () => {
        const check = jest.fn(async () => {
            throw new ApiError(409, "not_compatible", "no line");
        });
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-error-block")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.noLineBodyNoAccess"))).toBeTruthy();
        expect(screen.queryByTestId("active-contact-primary")).toBeNull();
        expect(screen.getByTestId("active-contact-cancel")).toBeTruthy();
    });

    it("locks the primary action and cancel while the open request runs", async () => {
        let resolveOpen: (value: {
            conversation_id: string;
            outcome: string;
            personal: boolean;
        }) => void = () => undefined;
        const open = jest.fn(
            () =>
                new Promise<{ conversation_id: string; outcome: string; personal: boolean }>(
                    (resolve) => {
                        resolveOpen = resolve;
                    },
                ),
        );
        const client = makeClient({ open: open as never });
        const { props } = await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-cancel").props.accessibilityState).toMatchObject(
                { disabled: true },
            ),
        );
        expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        expect(screen.getByText(translate("activeContact.open"))).toBeTruthy();
        await act(async () => {
            resolveOpen({ conversation_id: "conv_new", outcome: "created", personal: true });
        });
        await waitFor(() => expect(props.onOpened).toHaveBeenCalledTimes(1));
    });
});

describe("NewConversationSheet department recheck", () => {
    it("rechecks when the department changes and keeps the chosen department", async () => {
        const check = jest.fn(async (_org: string, body: { destination: unknown }) =>
            preview({
                assistant:
                    (body.destination as { kind: string }).kind === "department"
                        ? { agent_id: "ag_sales", name: "Sales Assistant" }
                        : null,
            }),
        );
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await typePhone("11912345678");
        await act(async () => {
            fireEvent(screen.getByTestId("active-contact-phone-input"), "blur");
        });
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-destination-department"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-department-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-department-select"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-department-dep_support")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-department-dep_support"));
        await waitFor(() =>
            expect(check).toHaveBeenCalledWith(
                "org_active",
                expect.objectContaining({
                    destination: { kind: "department", department_id: "dep_support" },
                }),
                expect.anything(),
            ),
        );
        await waitFor(() => expect(screen.getByText("Support")).toBeTruthy());
    });
});

describe("NewConversationSheet explainers and layers", () => {
    it("opens explainers by touch, closes on outside tap and includes the shared-line notice", async () => {
        await renderSheet();
        await waitForPicker();
        const targetTrigger = screen.getByTestId("active-contact-info-target");
        await fireEvent.press(targetTrigger);
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-info-popover-target")).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.infoTarget"))).toBeTruthy();
        expect(targetTrigger.props.accessibilityState).toMatchObject({ expanded: true });
        await fireEvent.press(
            screen.getByTestId("active-contact-info-overlay", {
                includeHiddenElements: true,
            }),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("active-contact-info-popover-target")).toBeNull(),
        );
        expect(
            screen.getByTestId("active-contact-info-target").props.accessibilityState,
        ).toMatchObject({ expanded: false });

        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-info-destination"));
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-info-popover-destination"),
            ).toBeTruthy(),
        );
        expect(screen.getByText(translate("activeContact.infoDestination"))).toBeTruthy();
        expect(screen.getByText(translate("activeContact.infoDestinationShared"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-info-phone"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-info-popover-phone")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-info-popover-destination")).toBeNull();
        expect(screen.getByText(translate("activeContact.infoPhone"))).toBeTruthy();

        await fireEvent.press(
            screen.getByTestId("active-contact-info-overlay", {
                includeHiddenElements: true,
            }),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("active-contact-info-popover-phone")).toBeNull(),
        );
        setFocusModality("keyboard");
        await fireEvent(screen.getByTestId("active-contact-info-destination"), "focus");
        await waitFor(() =>
            expect(
                screen.getByTestId("active-contact-info-popover-destination"),
            ).toBeTruthy(),
        );
        setFocusModality("pointer");
    });

    it("closes one layer per back press before closing the sheet", async () => {
        const { view, props } = await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-target-select"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-target-search-input")).toBeTruthy(),
        );
        await pressBack(view);
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        expect(props.onClose).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("active-contact-country-select"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-country-list")).toBeTruthy(),
        );
        await pressBack(view);
        await waitFor(() =>
            expect(screen.queryByTestId("active-contact-country-list")).toBeNull(),
        );
        expect(props.onClose).not.toHaveBeenCalled();
        await pressBack(view);
        expect(props.onClose).toHaveBeenCalledTimes(1);
    });

    it("closes the line list before the sheet on back", async () => {
        const { view, props } = await renderSheet();
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-select")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-line-select"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-line-list")).toBeTruthy(),
        );
        await pressBack(view);
        await waitFor(() => expect(screen.queryByTestId("active-contact-line-list")).toBeNull());
        expect(props.onClose).not.toHaveBeenCalled();
        await pressBack(view);
        expect(props.onClose).toHaveBeenCalledTimes(1);
    });

    it("opens an explainer on keyboard focus and toggles it from the trigger", async () => {
        await renderSheet();
        await waitForPicker();
        setFocusModality("keyboard");
        await fireEvent(screen.getByTestId("active-contact-info-target"), "focus");
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-info-popover-target")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("active-contact-info-target"));
        await waitFor(() =>
            expect(screen.queryByTestId("active-contact-info-popover-target")).toBeNull(),
        );
        setFocusModality("pointer");
        await fireEvent.press(screen.getByTestId("active-contact-info-target"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-info-popover-target")).toBeTruthy(),
        );
    });
});
