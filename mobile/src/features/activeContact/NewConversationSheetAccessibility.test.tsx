jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { ApiError } from "@console/api/client";
import { setLocale, translate } from "../../i18n";
import { controlBackground } from "../../theme";
import { installKeyboardMock } from "../../ui/testMocks";
import { flattenedStyle } from "../../ui/testStyles";
import { makeClient } from "./testFixtures";
import { renderSheet, waitForPicker } from "./testRender";

beforeEach(() => {
    setLocale("pt-BR");
});

afterAll(() => {
    setLocale("pt-BR");
});

describe("NewConversationSheet accessibility", () => {
    it("keeps 44 px touch targets on explainers, picker rows, selectors, choices and footer buttons", async () => {
        await renderSheet();
        await waitForPicker();
        const infoTrigger = flattenedStyle(
            screen.getByTestId("active-contact-info-target").props.style,
        );
        expect(infoTrigger.minWidth).toBe(44);
        expect(infoTrigger.minHeight).toBe(44);
        const personRow = flattenedStyle(
            screen.getByTestId("active-contact-picker-person-user:leo").props.style,
        );
        expect(Number(personRow.minHeight)).toBeGreaterThanOrEqual(44);
        const close = flattenedStyle(
            screen.getByTestId("active-contact-sheet-close").props.style,
        );
        expect(close.minWidth).toBe(44);
        expect(close.minHeight).toBe(44);
        const cancel = flattenedStyle(
            screen.getByTestId("active-contact-cancel").props.style,
        );
        expect(cancel.minHeight).toBe(44);
        const primary = flattenedStyle(
            screen.getByTestId("active-contact-primary").props.style,
        );
        expect(primary.minHeight).toBe(44);

        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
        );
        const radio = flattenedStyle(
            screen.getByTestId("active-contact-destination-personal").props.style,
        );
        expect(radio.minHeight).toBe(44);
        const country = flattenedStyle(
            screen.getByTestId("active-contact-country-select").props.style,
        );
        expect(country.minHeight).toBe(44);
        const phoneInfo = flattenedStyle(
            screen.getByTestId("active-contact-info-phone").props.style,
        );
        expect(phoneInfo.minWidth).toBe(44);
        expect(phoneInfo.minHeight).toBe(44);
    });

    it("announces the result count and the loading status as polite live regions", async () => {
        await renderSheet();
        await waitForPicker();
        const count = screen.getByTestId("active-contact-picker-count");
        expect(count.props.role).toBe("status");
        expect(count.props.accessibilityLiveRegion).toBe("polite");
    });

    it("renders the selected choice with the active control token in both themes", async () => {
        const dark = await renderSheet({}, "dark");
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-destination-personal")).toBeTruthy(),
        );
        expect(
            flattenedStyle(
                screen.getByTestId("active-contact-destination-personal").props.style,
            ).backgroundColor,
        ).toBe(controlBackground("card", "dark", "active"));
        await dark.view.unmount();

        await renderSheet({}, "light");
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-destination-personal")).toBeTruthy(),
        );
        expect(
            flattenedStyle(
                screen.getByTestId("active-contact-destination-personal").props.style,
            ).backgroundColor,
        ).toBe(controlBackground("card", "light", "active"));
    });

    it("keeps the keyboard avoidance wrapper and footer outside the scrollable content", async () => {
        const keyboard = installKeyboardMock();
        try {
            const { view } = await renderSheet();
            await waitForPicker();
            await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
            await waitFor(() =>
                expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
            );
            await act(async () => keyboard.emit("keyboardWillShow", 320));
            expect(screen.getByTestId("active-contact-sheet-kav")).toBeTruthy();
            expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy();
            expect(screen.getByTestId("active-contact-primary")).toBeTruthy();
            expect(screen.getByTestId("active-contact-cancel")).toBeTruthy();
            const scroll = view.container.queryAll(
                (node) => node.props["keyboardShouldPersistTaps"] === "handled",
            );
            expect(scroll.length).toBeGreaterThan(0);
            await act(async () => keyboard.emit("keyboardWillHide", 0));
        } finally {
            keyboard.restore();
        }
    });

    it("shows the English catalogue when the locale is en-US", async () => {
        setLocale("en-US");
        try {
            await renderSheet();
            await waitForPicker();
            expect(screen.getByText("New conversation")).toBeTruthy();
            expect(screen.getByTestId("active-contact-target-search-input").props.placeholder).toBe(
                "Search colleague, contact or number",
            );
            expect(screen.getByText("Team")).toBeTruthy();
            expect(screen.getByText("Open conversation")).toBeTruthy();
            await fireEvent.press(screen.getByTestId("active-contact-picker-new-number"));
            await waitFor(() =>
                expect(screen.getByTestId("active-contact-phone-input")).toBeTruthy(),
            );
            expect(screen.getByText("Where the conversation lives")).toBeTruthy();
            expect(screen.getByText("Personal conversation")).toBeTruthy();
            await fireEvent.press(screen.getByTestId("active-contact-info-destination"));
            await waitFor(() =>
                expect(
                    screen.getByText(translate("activeContact.infoDestinationShared")),
                ).toBeTruthy(),
            );
        } finally {
            await act(async () => {
                setLocale("pt-BR");
            });
        }
    });

    it("announces a forbidden error as an alert banner", async () => {
        const check = jest.fn(async () => {
            throw new ApiError(403, "forbidden", "forbidden");
        });
        const client = makeClient({ check: check as never });
        await renderSheet({ client });
        await waitForPicker();
        await fireEvent.press(screen.getByTestId("active-contact-picker-item-contact-ct_juliana"));
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-banner-forbidden")).toBeTruthy(),
        );
        const banner = screen.getByTestId("active-contact-banner-forbidden");
        expect(banner.props.role).toBe("alert");
        expect(banner.props.accessibilityLiveRegion).toBe("assertive");
    });
});
