jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { Text } from "react-native";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { platform } from "@console/platform";
import { OrgSwitchError } from "@console/session/organization";
import { I18nProvider, setLocale } from "../i18n";
import { flatCatalogs } from "../i18n/catalog";
import { storage as themeStorage } from "../platform/storage";
import { THEME_STORAGE_KEY, ThemeProvider, useTheme } from "../theme";
import { AccountScreen } from "./AccountScreen";

const mockReplace = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ replace: mockReplace }),
}));

const mockSignOut = jest.fn();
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
        role: "operator",
        level: "write",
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

function ThemeProbe() {
    const { mode } = useTheme();
    return <Text testID="theme-probe">{mode}</Text>;
}

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <ThemeProbe />
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    themeStorage.removeItem(THEME_STORAGE_KEY);
    setLocale("en-US");
    mockReplace.mockReset();
    mockSignOut.mockReset();
    mockSwitchOrg.mockReset();
});

afterEach(() => {
    setLocale("en-US");
    themeStorage.removeItem(THEME_STORAGE_KEY);
});

describe("AccountScreen", () => {
    it("shows the profile, role, organization and account sections", async () => {
        await wrap(<AccountScreen orgId="org_1" />);
        expect(screen.getByText("Account")).toBeTruthy();
        expect(screen.getByText("Ana Prado")).toBeTruthy();
        expect(screen.getByText("ana@example.com")).toBeTruthy();
        expect(screen.getByText("Operator")).toBeTruthy();
        expect(screen.getByText("Alpha Org")).toBeTruthy();
        expect(screen.getByText("Organization")).toBeTruthy();
        expect(screen.getByText("Preferences")).toBeTruthy();
        expect(screen.getByText("Sign out")).toBeTruthy();
    });

    it("switches the theme to light and persists it under the console key", async () => {
        await wrap(<AccountScreen orgId="org_1" />);
        expect(screen.getByTestId("theme-probe").props.children).toBe("dark");
        await fireEvent.press(screen.getByTestId("tab-light"));
        expect(screen.getByTestId("theme-probe").props.children).toBe("light");
        expect(themeStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
        await fireEvent.press(screen.getByTestId("tab-dark"));
        expect(screen.getByTestId("theme-probe").props.children).toBe("dark");
        expect(themeStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
    });

    it("switches the language and persists it under the console key", async () => {
        await wrap(<AccountScreen orgId="org_1" />);
        expect(screen.getByText("Preferences")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("tab-pt-BR"));
        const pt = flatCatalogs["pt-BR"];
        await waitFor(() =>
            expect(screen.getByText(pt["shell.accountName"])).toBeTruthy(),
        );
        expect(screen.getByText(pt["shell.accountPreferencesTitle"])).toBeTruthy();
        expect(screen.getByText(pt["shell.accountSignOut"])).toBeTruthy();
        expect(platform().storage.getItem("poph-console.locale")).toBe("pt-BR");
        await fireEvent.press(screen.getByTestId("tab-en-US"));
        await waitFor(() => expect(screen.getByText("Account")).toBeTruthy());
        expect(platform().storage.getItem("poph-console.locale")).toBe("en-US");
    });

    it("signs out once while the request is pending and returns to login", async () => {
        let resolveSignOut: () => void = () => undefined;
        mockSignOut.mockReturnValue(
            new Promise<void>((resolve) => {
                resolveSignOut = resolve;
            }),
        );
        await wrap(<AccountScreen orgId="org_1" />);
        await fireEvent.press(screen.getByTestId("account-sign-out"));
        expect(mockSignOut).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("account-sign-out").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(screen.getByTestId("account-sign-out"));
        expect(mockSignOut).toHaveBeenCalledTimes(1);
        resolveSignOut();
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/login"));
    });

    it("shows the sign-out error and keeps the screen", async () => {
        mockSignOut.mockRejectedValue(new Error("offline"));
        await wrap(<AccountScreen orgId="org_1" />);
        await fireEvent.press(screen.getByTestId("account-sign-out"));
        await waitFor(() => expect(screen.getByText("Could not sign out. Try again.")).toBeTruthy());
        expect(mockReplace).not.toHaveBeenCalled();
    });

    it("opens the organization switcher and navigates after switching", async () => {
        mockSwitchOrg.mockResolvedValue({ id: "org_2", name: "Beta Org" });
        await wrap(<AccountScreen orgId="org_1" />);
        await fireEvent.press(screen.getByTestId("account-org-row"));
        expect(screen.getByTestId("org-switcher-sheet")).toBeTruthy();
        expect(screen.getByText("Beta Org")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() => expect(mockSwitchOrg).toHaveBeenCalledWith("tenant_b"));
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/orgs/org_2/inbox"));
    });

    it("shows a refused organization switch on the account screen", async () => {
        mockSwitchOrg.mockRejectedValue(new OrgSwitchError("org-not-mapped"));
        await wrap(<AccountScreen orgId="org_1" />);
        await fireEvent.press(screen.getByTestId("account-org-row"));
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() =>
            expect(screen.getByTestId("org-switcher-error").props.children).toBe(
                "That organization is not available in this Console yet.",
            ),
        );
    });
});
