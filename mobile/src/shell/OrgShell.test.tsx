jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { act, waitFor } from "@testing-library/react-native";
import { Dimensions, StyleSheet, Text } from "react-native";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { TouchableOpacity } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { configurePlatform } from "@console/platform";
import { resetContactsCapabilityCache } from "../features/contacts/contactsCapability";
import { I18nProvider, setLocale } from "../i18n";
import { spacing, ThemeProvider, useTheme } from "../theme";
import { Screen } from "../ui";
import { installKeyboardMock } from "../ui/testMocks";
import { OrgShell } from "./OrgShell";

const INSETS = {
    gestures: { top: 44, right: 0, bottom: 24, left: 0 },
    threeButton: { top: 24, right: 0, bottom: 48, left: 0 },
    sideCutout: { top: 24, right: 0, bottom: 16, left: 40 },
    zero: { top: 0, right: 0, bottom: 0, left: 0 },
};

const mockReplace = jest.fn();
const mockPathname = { current: "/orgs/org_1/inbox" };
jest.mock("expo-router", () => ({
    useRouter: () => ({ replace: mockReplace }),
    usePathname: () => mockPathname.current,
}));

const mockEventsValue = {
    orgId: "org_1",
    events: [],
    status: "open",
    error: null,
    lastEventId: null,
    openGeneration: 1,
    reconnect: jest.fn(),
    inboxUnread: 2,
    inboxUnreadConversations: {},
    internalUnread: 1,
    internalUnreadConversations: {},
    refreshUnread: jest.fn(),
    resetInternalUnread: jest.fn(),
};

jest.mock("./OrgEventsProvider", () => ({
    useOrgEventsContext: () => mockEventsValue,
}));

const mockSwitchOrg = jest.fn();
const mockSessionValue = {
    session: {
        token: "poph_token",
        scope: "org",
        orgs: [
            {
                id: "org_1",
                name: "Alpha Org",
                slug: "alpha",
                status: "active",
                external_tenant_id: "tenant_a",
                config: {},
                created_at: 1,
                updated_at: 1,
                version: 1,
            },
        ],
        kind: "human",
        role: "owner",
        level: "admin",
        user: {
            id: "usr_ana",
            display_name: "Ana Prado",
            email: "ana@example.com",
            organizations: [],
        },
    },
    memberships: [
        { tenantId: "tenant_a", name: "Alpha Org", current: true },
        { tenantId: "tenant_b", name: "Beta Org", current: false },
    ],
    activeOrgId: "org_1",
    switching: false,
    signOut: jest.fn(),
    switchOrg: mockSwitchOrg,
};

jest.mock("../session", () => ({
    useSession: () => mockSessionValue,
}));

const mockBrandValue: { current: { symbol?: string } | null } = { current: null };

jest.mock("../platform/brand", () => ({
    embeddedBrand: () => mockBrandValue.current,
}));

function ThemeSwitcher() {
    const { setTheme } = useTheme();
    return (
        <TouchableOpacity testID="to-light" onPress={() => setTheme("light")}>
            <Text>light</Text>
        </TouchableOpacity>
    );
}

const BRAND_SYMBOL =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><path d="M1 1h98" fill="#111111"/></svg>';

function wrap(ui: ReactElement, insets?: EdgeInsets) {
    return render(
        <ThemeProvider>
            <I18nProvider>
                {insets === undefined ? (
                    ui
                ) : (
                    <SafeAreaInsetsContext.Provider value={insets}>
                        {ui}
                    </SafeAreaInsetsContext.Provider>
                )}
            </I18nProvider>
        </ThemeProvider>,
    );
}

const defaultFetch = (input: string | URL | Request, init?: RequestInit) =>
    globalThis.fetch(input, init);

function jsonResponse(status: number, body: unknown): Response {
    const text = JSON.stringify(body);
    return {
        status,
        ok: status >= 200 && status < 300,
        headers: new Headers({ "content-type": "application/json" }),
        text: async () => text,
        json: async () => body,
        blob: async () => new Blob([text]),
        arrayBuffer: async () => new TextEncoder().encode(text).buffer,
    } as unknown as Response;
}

beforeEach(() => {
    mockBrandValue.current = null;
    setLocale("en-US");
    mockReplace.mockReset();
    mockPathname.current = "/orgs/org_1/inbox";
    mockEventsValue.status = "open";
    mockEventsValue.inboxUnread = 2;
    mockEventsValue.internalUnread = 1;
    resetContactsCapabilityCache();
    configurePlatform({ fetch: defaultFetch });
});

describe("OrgShell", () => {
    it("shows the org header, live status, tab badges and content", async () => {
        await wrap(
            <OrgShell orgId="org_1">
                <Text testID="child-content">Body</Text>
            </OrgShell>,
        );
        expect(screen.getByTestId("org-header-name").props.children).toBe("Alpha Org");
        expect(screen.getByTestId("org-switcher-button").props.accessibilityLabel).toBe(
            "Switch company: Alpha Org",
        );
        expect(screen.getByText("Live")).toBeTruthy();
        expect(screen.getByText("2")).toBeTruthy();
        expect(screen.getByText("1")).toBeTruthy();
        expect(screen.getByTestId("child-content")).toBeTruthy();
        expect(screen.getByTestId("tab-inbox").props.accessibilityState).toEqual({
            selected: true,
        });
    });

    it("uses the building icon in the header without brand art", async () => {
        const { toJSON } = await wrap(<OrgShell orgId="org_1" />);
        expect(screen.queryByTestId("org-brand-symbol")).toBeNull();
        expect(JSON.stringify(toJSON())).toContain("M4 21V5");
        const button = StyleSheet.flatten(screen.getByTestId("org-switcher-button").props.style);
        expect(button.minHeight).toBe(44);
    });

    it("uses the brand symbol in the header and keeps the switcher behavior", async () => {
        mockBrandValue.current = { symbol: BRAND_SYMBOL };
        const { toJSON } = await wrap(<OrgShell orgId="org_1" />);
        expect(screen.getByTestId("org-brand-symbol", { hidden: true })).toBeTruthy();
        expect(JSON.stringify(toJSON())).toContain("M1 1h98");
        expect(JSON.stringify(toJSON())).not.toContain("M4 21V5");
        const button = screen.getByTestId("org-switcher-button");
        expect(StyleSheet.flatten(button.props.style).minHeight).toBe(44);
        expect(button.props.accessibilityLabel).toBe("Switch company: Alpha Org");
        expect(screen.getByTestId("org-header-name").props.children).toBe("Alpha Org");
        await fireEvent.press(button);
        expect(screen.getByTestId("org-switcher-sheet")).toBeTruthy();
    });

    it("keeps the brand symbol in the header in the light theme", async () => {
        mockBrandValue.current = { symbol: BRAND_SYMBOL };
        await render(
            <ThemeProvider>
                <I18nProvider>
                    <ThemeSwitcher />
                    <OrgShell orgId="org_1" />
                </I18nProvider>
            </ThemeProvider>,
        );
        await fireEvent.press(screen.getByTestId("to-light"));
        expect(screen.getByTestId("org-brand-symbol", { hidden: true })).toBeTruthy();
        expect(screen.getByTestId("org-header-name").props.children).toBe("Alpha Org");
    });

    it("hides the live status and never says reconnecting in the main header", async () => {
        mockEventsValue.status = "retrying";
        await wrap(<OrgShell orgId="org_1" />);
        expect(screen.queryByTestId("org-events-status")).toBeNull();
        expect(screen.queryByTestId("org-events-status-label")).toBeNull();
        expect(screen.queryByText("Reconnecting…")).toBeNull();
        expect(screen.queryByText("Live")).toBeNull();
    });

    it("navigates between tabs and ignores the active tab", async () => {
        await wrap(<OrgShell orgId="org_1" />);
        await fireEvent.press(screen.getByTestId("tab-inbox"));
        expect(mockReplace).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("tab-internal"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal");
        await fireEvent.press(screen.getByTestId("tab-bot"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/bot");
        await fireEvent.press(screen.getByTestId("header-account-button"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/account");
    });

    it("marks the tab that matches the current path and opens the org switcher", async () => {
        mockPathname.current = "/orgs/org_1/account";
        await wrap(<OrgShell orgId="org_1" />);
        expect(screen.getByTestId("tab-account").props.accessibilityState).toEqual({
            selected: true,
        });
        await fireEvent.press(screen.getByTestId("org-switcher-button"));
        expect(screen.getByTestId("org-switcher-sheet")).toBeTruthy();
        expect(screen.getByText("Beta Org")).toBeTruthy();
    });

    it.each(Object.entries(INSETS))(
        "owns each safe-area edge once and passes zero to child screens for %s",
        async (_name, insets) => {
            await wrap(
                <OrgShell orgId="org_1">
                    <Screen testID="child-screen" title="Child">
                        <Text>Body</Text>
                    </Screen>
                </OrgShell>,
                insets,
            );
            const top = StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style);
            expect(top.paddingTop).toBe(insets.top);
            expect(top.paddingLeft).toBe(insets.left);
            expect(top.paddingRight).toBe(insets.right);
            expect(top.backgroundColor).not.toBeUndefined();
            const header = StyleSheet.flatten(screen.getByTestId("org-header").props.style);
            expect(header.paddingTop).toBe(spacing.md);
            expect(header.paddingBottom).toBe(spacing.md);
            expect(header.paddingLeft).toBe(spacing.lg);
            expect(header.paddingRight).toBe(spacing.lg);
            expect(header.backgroundColor).not.toBeUndefined();
            const content = StyleSheet.flatten(screen.getByTestId("org-content").props.style);
            expect(content.paddingLeft).toBe(insets.left);
            expect(content.paddingRight).toBe(insets.right);
            expect(content.paddingTop).toBeUndefined();
            expect(content.paddingBottom).toBeUndefined();
            const bar = StyleSheet.flatten(screen.getByTestId("shell-tabbar").props.style);
            expect(bar.paddingBottom).toBe(insets.bottom);
            const child = StyleSheet.flatten(screen.getByTestId("child-screen").props.style);
            expect(child.paddingTop).toBe(0);
            expect(child.paddingRight).toBe(0);
            expect(child.paddingBottom).toBe(0);
            expect(child.paddingLeft).toBe(0);
            expect(screen.getByTestId("org-shell-kav")).toBeTruthy();
        },
    );

    it.each([0, 24, 48])(
        "puts the status-bar inset %i on the outer container with and without the main header",
        async (top) => {
            const insets = { top, right: 0, bottom: 0, left: 0 };
            const withHeader = await wrap(
                <OrgShell orgId="org_1">
                    <Screen testID="child-screen" title="Child">
                        <Text>Body</Text>
                    </Screen>
                </OrgShell>,
                insets,
            );
            expect(
                StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style).paddingTop,
            ).toBe(top);
            expect(screen.getByTestId("org-header")).toBeTruthy();
            expect(
                StyleSheet.flatten(screen.getByTestId("child-screen").props.style).paddingTop,
            ).toBe(0);
            await withHeader.unmount();

            mockPathname.current = "/orgs/org_1/inbox/conv_1";
            await wrap(
                <OrgShell orgId="org_1">
                    <Screen testID="child-screen" title="Child">
                        <Text>Body</Text>
                    </Screen>
                </OrgShell>,
                insets,
            );
            expect(
                StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style).paddingTop,
            ).toBe(top);
            expect(screen.queryByTestId("org-header")).toBeNull();
            expect(
                StyleSheet.flatten(screen.getByTestId("child-screen").props.style).paddingTop,
            ).toBe(0);
        },
    );

    it("shows the Contacts tab when the server reports contacts and opens the route", async () => {
        const fetchMock = jest.fn(async (url: string | URL | Request) => {
            expect(String(url)).toContain("/admin/v1/orgs/org_1/capabilities");
            return jsonResponse(200, { contacts: { available: true } });
        });
        configurePlatform({ fetch: fetchMock as unknown as typeof defaultFetch });
        await wrap(<OrgShell orgId="org_1" />);
        await waitFor(() => expect(screen.getByTestId("tab-contacts")).toBeTruthy());
        expect(fetchMock).toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("tab-contacts"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/contacts");
    });

    it("hides the Contacts tab on an old server without the capability", async () => {
        const fetchMock = jest.fn(async () =>
            jsonResponse(200, {
                llm: { configured: false, default_model: null },
                search: { ready: true },
                handoff: { native_tool: true },
            }),
        );
        configurePlatform({ fetch: fetchMock as unknown as typeof defaultFetch });
        await wrap(<OrgShell orgId="org_1" />);
        await waitFor(() => expect(fetchMock).toHaveBeenCalled());
        await act(async () => {
            await Promise.resolve();
        });
        expect(screen.queryByTestId("tab-contacts")).toBeNull();
        expect(screen.getByTestId("tab-account")).toBeTruthy();
    });

    it("hides the Contacts tab when the capabilities route fails", async () => {
        const fetchMock = jest.fn(async () =>
            jsonResponse(404, { code: "not_found", message: "not found" }),
        );
        configurePlatform({ fetch: fetchMock as unknown as typeof defaultFetch });
        await wrap(<OrgShell orgId="org_1" />);
        await waitFor(() => expect(fetchMock).toHaveBeenCalled());
        await act(async () => {
            await Promise.resolve();
        });
        expect(screen.queryByTestId("tab-contacts")).toBeNull();
    });

    it("hides the main header and tabs on the contact details route and passes the bottom inset", async () => {
        mockPathname.current = "/orgs/org_1/contacts/ct_1";
        await wrap(
            <OrgShell orgId="org_1">
                <Screen testID="child-screen" title="Contact">
                    <Text>Body</Text>
                </Screen>
            </OrgShell>,
            INSETS.gestures,
        );
        expect(screen.getByTestId("org-shell-top")).toBeTruthy();
        expect(screen.queryByTestId("org-header")).toBeNull();
        expect(screen.queryByTestId("shell-tabbar")).toBeNull();
        const top = StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style);
        expect(top.paddingTop).toBe(INSETS.gestures.top);
        const child = StyleSheet.flatten(screen.getByTestId("child-screen").props.style);
        expect(child.paddingTop).toBe(0);
        expect(child.paddingBottom).toBe(INSETS.gestures.bottom);
    });

    it("hides the main header and tabs on conversation routes and passes the bottom inset", async () => {
        mockPathname.current = "/orgs/org_1/inbox/conv_1/details";
        await wrap(
            <OrgShell orgId="org_1">
                <Screen testID="child-screen" title="Details">
                    <Text>Body</Text>
                </Screen>
            </OrgShell>,
            INSETS.gestures,
        );
        expect(screen.getByTestId("org-shell-top")).toBeTruthy();
        expect(screen.queryByTestId("org-header")).toBeNull();
        expect(screen.queryByTestId("shell-tabbar")).toBeNull();
        const top = StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style);
        expect(top.paddingTop).toBe(INSETS.gestures.top);
        const child = StyleSheet.flatten(screen.getByTestId("child-screen").props.style);
        expect(child.paddingTop).toBe(0);
        expect(child.paddingRight).toBe(0);
        expect(child.paddingBottom).toBe(INSETS.gestures.bottom);
        expect(child.paddingLeft).toBe(0);
    });

    it.each([
        "/orgs/org_1/inbox/conv_1",
        "/orgs/org_1/internal/line/conv_1",
        "/orgs/org_1/internal/conv_1",
        "/orgs/org_1/bot/thread_1",
    ])("hides the main header and tabs on %s", async (pathname) => {
        mockPathname.current = pathname;
        await wrap(<OrgShell orgId="org_1" />, INSETS.threeButton);
        expect(screen.queryByTestId("org-header")).toBeNull();
        expect(screen.queryByTestId("shell-tabbar")).toBeNull();
        expect(screen.getByTestId("org-shell-top")).toBeTruthy();
    });

    it.each([
        "/orgs/org_1/inbox",
        "/orgs/org_1/internal",
        "/orgs/org_1/internal/new",
        "/orgs/org_1/contacts",
        "/orgs/org_1/bot",
        "/orgs/org_1/account",
    ])("keeps the main header and tabs on %s", async (pathname) => {
        mockPathname.current = pathname;
        await wrap(<OrgShell orgId="org_1" />, INSETS.threeButton);
        expect(screen.getByTestId("org-header")).toBeTruthy();
        expect(screen.getByTestId("shell-tabbar")).toBeTruthy();
    });

    it("hides the tabs only while a keyboard covers the bottom", async () => {
        const keyboard = installKeyboardMock();
        try {
            await wrap(
                <OrgShell orgId="org_1">
                    <Text>Body</Text>
                </OrgShell>,
                INSETS.gestures,
            );
            expect(screen.getByTestId("shell-tabbar")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 300));
            expect(screen.queryByTestId("shell-tabbar")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillShow", 240));
            expect(screen.queryByTestId("shell-tabbar")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("shell-tabbar")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 300));
            expect(screen.queryByTestId("shell-tabbar")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillHide", 0));
            expect(screen.getByTestId("shell-tabbar")).toBeTruthy();
        } finally {
            keyboard.restore();
        }
    });

    it("hides the organization header on a compact keyboard layout", async () => {
        const keyboard = installKeyboardMock();
        const original = Dimensions.get("window");
        await act(async () => {
            Dimensions.set({ window: { ...original, width: 360, height: 640 }, screen: { ...original, width: 360, height: 640 } });
        });
        try {
            await wrap(
                <OrgShell orgId="org_1">
                    <Text>Body</Text>
                </OrgShell>,
                INSETS.gestures,
            );
            expect(screen.getByTestId("org-header")).toBeTruthy();
            const contentPadding = () =>
                StyleSheet.flatten(screen.getByTestId("org-content").props.style).paddingTop;
            expect(contentPadding()).toBeUndefined();
            await act(async () => keyboard.emit("keyboardWillShow", 275));
            expect(screen.queryByTestId("org-header")).toBeNull();
            expect(screen.queryByTestId("shell-tabbar")).toBeNull();
            expect(contentPadding()).toBeUndefined();
            expect(
                StyleSheet.flatten(screen.getByTestId("org-shell-top").props.style).paddingTop,
            ).toBe(INSETS.gestures.top);
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("org-header")).toBeTruthy();
            expect(contentPadding()).toBeUndefined();
        } finally {
            keyboard.restore();
            await act(async () => {
                Dimensions.set({ window: original, screen: original });
            });
        }
    });

    it("pads the shell window by the keyboard height and restores it on close", async () => {
        const keyboard = installKeyboardMock();
        try {
            await wrap(
                <OrgShell orgId="org_1">
                    <Text>Body</Text>
                </OrgShell>,
                INSETS.gestures,
            );
            const kav = screen.getByTestId("org-shell-kav");
            await act(async () => {
                fireEvent(kav, "layout", {
                    nativeEvent: { layout: { x: 0, y: 0, width: 390, height: 844 } },
                    persist: () => undefined,
                });
            });
            const paddingBottom = () =>
                StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom;
            expect(paddingBottom()).toBe(0);
            await act(async () => {
                keyboard.emit("keyboardWillShow", 300);
            });
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom,
                ).toBe(300),
            );
            await act(async () => {
                keyboard.emit("keyboardWillShow", 240);
            });
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom,
                ).toBe(240),
            );
            await act(async () => {
                keyboard.emit("keyboardWillShow", 0);
            });
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom,
                ).toBe(0),
            );
            await act(async () => {
                keyboard.emit("keyboardWillShow", 300);
            });
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom,
                ).toBe(300),
            );
            await act(async () => {
                keyboard.emit("keyboardWillHide", 0);
            });
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("org-shell-kav").props.style).paddingBottom,
                ).toBe(0),
            );
        } finally {
            keyboard.restore();
        }
    });
});
