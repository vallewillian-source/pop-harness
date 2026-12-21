jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { Text } from "react-native";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale } from "../i18n";
import { ThemeProvider } from "../theme";
import { OrgShell } from "./OrgShell";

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

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    mockReplace.mockReset();
    mockPathname.current = "/orgs/org_1/inbox";
    mockEventsValue.status = "open";
    mockEventsValue.inboxUnread = 2;
    mockEventsValue.internalUnread = 1;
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

    it("shows the reconnecting status when the stream is not open", async () => {
        mockEventsValue.status = "retrying";
        await wrap(<OrgShell orgId="org_1" />);
        expect(screen.getByText("Reconnecting…")).toBeTruthy();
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
});
