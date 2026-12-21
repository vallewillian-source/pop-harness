jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { OrgSwitchError } from "@console/session/organization";
import { I18nProvider, setLocale } from "../i18n";
import { ThemeProvider } from "../theme";
import { OrgPickerScreen } from "./OrgPickerScreen";

const mockReplace = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ replace: mockReplace }),
}));

jest.mock("../core/uiConfig", () => ({
    useUiConfig: () => ({ product_name: "Stubbed Product" }),
}));

const mockSwitchOrg = jest.fn();
const mockSignOut = jest.fn();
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
    signOut: mockSignOut,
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
    mockSwitchOrg.mockReset();
    mockSignOut.mockReset();
    mockSessionValue.memberships = [
        { tenantId: "tenant_a", name: "Alpha Org", current: true },
        { tenantId: "tenant_b", name: "Beta Org", current: false },
    ];
});

describe("OrgPickerScreen", () => {
    it("lists the organizations with the brand and current tag", async () => {
        await wrap(<OrgPickerScreen />);
        expect(screen.getByText("Choose an organization")).toBeTruthy();
        expect(screen.getByText("Stubbed Product")).toBeTruthy();
        expect(screen.getByText("Select the organization you want to open.")).toBeTruthy();
        expect(screen.getByText("Alpha Org")).toBeTruthy();
        expect(screen.getByText("Beta Org")).toBeTruthy();
        expect(screen.getByText("current")).toBeTruthy();
        expect(screen.getByTestId("org-option-tenant_a").props.accessibilityState).toMatchObject({
            selected: true,
        });
    });

    it("opens the current organization and switches to another one", async () => {
        mockSwitchOrg.mockResolvedValue({ id: "org_2", name: "Beta Org" });
        await wrap(<OrgPickerScreen />);
        await fireEvent.press(screen.getByTestId("org-option-tenant_a"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/inbox");

        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() => expect(mockSwitchOrg).toHaveBeenCalledWith("tenant_b"));
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/orgs/org_2/inbox"));
    });

    it("shows the organization switch error", async () => {
        mockSwitchOrg.mockRejectedValue(new OrgSwitchError("not-a-member"));
        await wrap(<OrgPickerScreen />);
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() =>
            expect(screen.getByTestId("org-picker-error").props.children).toBe(
                "You are not a member of that organization.",
            ),
        );
        expect(mockReplace).not.toHaveBeenCalled();
    });

    it("shows the empty state and signs out with the account action", async () => {
        mockSessionValue.memberships = [];
        mockSignOut.mockResolvedValue(undefined);
        await wrap(<OrgPickerScreen />);
        expect(screen.getByText("No organization")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("org-picker-sign-out"));
        await waitFor(() => expect(mockSignOut).toHaveBeenCalledTimes(1));
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/login"));
    });

    it("reports a sign-out failure on the picker", async () => {
        mockSignOut.mockRejectedValue(new Error("offline"));
        await wrap(<OrgPickerScreen />);
        await fireEvent.press(screen.getByTestId("org-picker-sign-out"));
        await waitFor(() =>
            expect(screen.getByText("Could not sign out. Try again.")).toBeTruthy(),
        );
        expect(mockReplace).not.toHaveBeenCalled();
    });
});
