jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { OrgSwitchError } from "@console/session/organization";
import { I18nProvider, setLocale } from "../i18n";
import { ThemeProvider } from "../theme";
import {
    OrgSwitcher,
    OrgSwitcherSheet,
    orgOptions,
    orgSwitchErrorKey,
    type OrgOption,
} from "./OrgSwitcher";

const mockReplace = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ replace: mockReplace }),
}));

const mockSwitchOrg = jest.fn();
const mockClose = jest.fn();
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
            display_name: "Ana",
            email: "ana@example.com",
            organizations: [],
        },
    },
    memberships: [
        { tenantId: "tenant_a", name: "Alpha Org", current: true },
        { tenantId: "tenant_b", name: "Beta Org", current: false },
    ],
    switching: false,
    switchOrg: mockSwitchOrg,
};

jest.mock("../session", () => ({
    useSession: () => mockSessionValue,
}));

const OPTIONS: OrgOption[] = [
    { key: "tenant_a", orgId: "org_1", tenantId: "tenant_a", name: "Alpha Org", current: true },
    { key: "tenant_b", orgId: null, tenantId: "tenant_b", name: "Beta Org", current: false },
];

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
    mockClose.mockReset();
});

describe("orgOptions", () => {
    it("maps memberships to organizations and marks the current one", () => {
        const options = orgOptions(
            {
                orgs: mockSessionValue.session.orgs,
                memberships: mockSessionValue.memberships,
            },
            "org_1",
        );
        expect(options).toEqual([
            {
                key: "tenant_a",
                orgId: "org_1",
                tenantId: "tenant_a",
                name: "Alpha Org",
                current: true,
            },
            {
                key: "tenant_b",
                orgId: null,
                tenantId: "tenant_b",
                name: "Beta Org",
                current: false,
            },
        ]);
        expect(orgOptions(null)).toEqual([]);
    });
});

describe("orgSwitchErrorKey", () => {
    it("maps organization switch errors to Console notices", () => {
        expect(orgSwitchErrorKey(new OrgSwitchError("already-switching"))).toBe(
            "navigation.orgSwitchInProgress",
        );
        expect(orgSwitchErrorKey(new OrgSwitchError("not-a-member"))).toBe(
            "navigation.orgSwitchNotMember",
        );
        expect(orgSwitchErrorKey(new OrgSwitchError("org-not-mapped"))).toBe(
            "navigation.orgSwitchNotMapped",
        );
        expect(orgSwitchErrorKey(new Error("offline"))).toBe("navigation.orgSwitchFailed");
    });
});

describe("OrgSwitcherSheet", () => {
    it("lists organizations with the current tag and selects another one", async () => {
        const onSelect = jest.fn();
        await wrap(
            <OrgSwitcherSheet
                visible
                onClose={mockClose}
                options={OPTIONS}
                pendingId={null}
                busy={false}
                error={null}
                onSelect={onSelect}
            />,
        );
        expect(screen.getByText("Select organization")).toBeTruthy();
        expect(screen.getByText("Available organizations")).toBeTruthy();
        expect(screen.getByText("Alpha Org")).toBeTruthy();
        expect(screen.getByText("current")).toBeTruthy();
        expect(screen.getByTestId("org-option-tenant_a").props.accessibilityState).toMatchObject({
            selected: true,
        });
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        expect(onSelect).toHaveBeenCalledWith(OPTIONS[1]);
    });

    it("shows the switch progress, error and empty states", async () => {
        await wrap(
            <OrgSwitcherSheet
                visible
                onClose={mockClose}
                options={OPTIONS}
                pendingId="tenant_b"
                busy
                error="You are not a member of that organization."
                onSelect={jest.fn()}
            />,
        );
        expect(screen.getByText("An organization switch is already in progress.")).toBeTruthy();
        expect(screen.getByTestId("org-switcher-error").props.children).toBe(
            "You are not a member of that organization.",
        );
        expect(screen.getByTestId("org-option-tenant_a").props.accessibilityState).toMatchObject({
            disabled: true,
        });
    });

    it("shows the empty state without organizations", async () => {
        await wrap(
            <OrgSwitcherSheet
                visible
                onClose={mockClose}
                options={[]}
                pendingId={null}
                busy={false}
                error={null}
                onSelect={jest.fn()}
            />,
        );
        expect(screen.getByTestId("org-switcher-empty")).toBeTruthy();
        expect(screen.getByText("No organization")).toBeTruthy();
    });
});

describe("OrgSwitcher", () => {
    it("switches organization through the session and returns to the inbox", async () => {
        mockSwitchOrg.mockResolvedValue({ id: "org_2", name: "Beta Org" });
        await wrap(<OrgSwitcher visible onClose={mockClose} currentOrgId="org_1" />);
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() => expect(mockSwitchOrg).toHaveBeenCalledWith("tenant_b"));
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/orgs/org_2/inbox"));
        expect(mockClose).toHaveBeenCalledTimes(1);
    });

    it("closes without switching when the current organization is selected", async () => {
        await wrap(<OrgSwitcher visible onClose={mockClose} currentOrgId="org_1" />);
        await fireEvent.press(screen.getByTestId("org-option-tenant_a"));
        expect(mockSwitchOrg).not.toHaveBeenCalled();
        expect(mockReplace).not.toHaveBeenCalled();
        expect(mockClose).toHaveBeenCalledTimes(1);
    });

    it("shows the translated error when the switch is refused", async () => {
        mockSwitchOrg.mockRejectedValue(new OrgSwitchError("not-a-member"));
        await wrap(<OrgSwitcher visible onClose={mockClose} currentOrgId="org_1" />);
        await fireEvent.press(screen.getByTestId("org-option-tenant_b"));
        await waitFor(() =>
            expect(screen.getByTestId("org-switcher-error").props.children).toBe(
                "You are not a member of that organization.",
            ),
        );
        expect(mockReplace).not.toHaveBeenCalled();
        expect(mockClose).not.toHaveBeenCalled();
    });
});
