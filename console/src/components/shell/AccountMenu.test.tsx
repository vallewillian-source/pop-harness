import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { INBOX_SOUND_STORAGE_KEY } from "../../hooks/useInboxAlerts";
import { forceLocale, translate } from "../../i18n";
import { notificationPreferenceKey } from "../../notifications/preferences";
import { THEME_STORAGE_KEY, ThemeProvider } from "../../ui/theme";
import { AccountMenu } from "./AccountMenu";
import { ConsoleModeProvider } from "./mode";

const ORG = "org_1";

function stubNotification(
    permission: NotificationPermission,
    next: NotificationPermission = permission,
) {
    const notification: {
        permission: NotificationPermission;
        requestPermission: ReturnType<typeof vi.fn>;
    } = {
        permission,
        requestPermission: vi.fn(async () => {
            notification.permission = next;
            return next;
        }),
    };
    vi.stubGlobal("Notification", notification);
    return notification;
}

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: { scope: "org", orgs: [] },
        signOut: () => undefined,
        canAdmin: true,
    }),
}));

function build(global = false, trigger?: ReactNode) {
    return render(
        <MemoryRouter>
            <ThemeProvider>
                <ConsoleModeProvider>
                    <AccountMenu
                        orgId="org_1"
                        orgName="Old Market"
                        onOpenShortcuts={() => undefined}
                        global={global}
                        trigger={trigger}
                    />
                </ConsoleModeProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function openMenu() {
    fireEvent.click(screen.getByRole("button", { name: "Account · Account menu" }));
}

beforeEach(() => {
    window.localStorage.clear();
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    window.localStorage.removeItem(INBOX_SOUND_STORAGE_KEY);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

afterEach(() => {
    vi.unstubAllGlobals();
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    window.localStorage.clear();
    forceLocale("en-US");
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

function LocationProbe() {
    const location = useLocation();
    return <output data-testid="location">{location.pathname}</output>;
}

describe("account menu help", () => {
    it("navigates to the help screen from the organisation menu", () => {
        const onOpenShortcuts = vi.fn();
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
                <ThemeProvider>
                    <ConsoleModeProvider>
                        <AccountMenu
                            orgId="org_1"
                            orgName="Old Market"
                            onOpenShortcuts={onOpenShortcuts}
                        />
                        <LocationProbe />
                    </ConsoleModeProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );
        openMenu();

        fireEvent.click(screen.getByRole("menuitem", { name: "Help" }));

        expect(screen.getByTestId("location")).toHaveTextContent("/orgs/org_1/ajuda");
        expect(onOpenShortcuts).not.toHaveBeenCalled();
    });
});

describe("account menu theme switch", () => {
    it("offers the target light theme in the organisation menu", () => {
        build();
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });

    it("offers the theme switch in the global menu", () => {
        build(true);
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });

    it("switches to light and persists it", () => {
        build();
        openMenu();
        fireEvent.click(screen.getByRole("menuitem", { name: "Switch to Light" }));

        expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
        expect(document.documentElement).toHaveAttribute("data-theme", "light");

        openMenu();
        expect(screen.getByRole("menuitem", { name: "Switch to Dark" })).toBeInTheDocument();
    });

    it("replaces the default trigger when a trigger is given", () => {
        build(false, <button type="button">Account card</button>);

        expect(
            screen.queryByRole("button", { name: "Account · Account menu" }),
        ).not.toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Account card" }));

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });
});

describe("account menu notifications", () => {
    it("reports unsupported without the browser API", () => {
        vi.stubGlobal("Notification", undefined);
        build();
        openMenu();

        const item = screen.getByRole("menuitem", { name: "Notifications: Not supported" });
        expect(item).not.toBeDisabled();
    });

    it("reports blocked when the browser denied permission", () => {
        stubNotification("denied");
        build();
        openMenu();

        const item = screen.getByRole("menuitem", { name: "Notifications: Blocked" });
        expect(item).not.toBeDisabled();
    });

    it("reports an insecure address when the page is not a secure context", () => {
        stubNotification("default");
        vi.stubGlobal("isSecureContext", false);
        build();
        openMenu();

        expect(
            screen.getByRole("menuitem", { name: "Notifications: Insecure address" }),
        ).toBeInTheDocument();
    });

    it("reports off for the default permission and unset or off preferences", () => {
        stubNotification("default");
        build();
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Notifications: Off" })).toBeInTheDocument();
    });

    it("reports off for a granted permission with the preference unset", () => {
        stubNotification("granted");
        build();
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Notifications: Off" })).toBeInTheDocument();
    });

    it("reports active for a granted permission with the preference on", () => {
        stubNotification("granted");
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        build();
        openMenu();

        expect(
            screen.getByRole("menuitem", { name: "Notifications: Active" }),
        ).toBeInTheDocument();
    });

    it("opens the notification settings dialog from the menu entry", async () => {
        stubNotification("default");
        build();
        openMenu();

        fireEvent.click(screen.getByRole("menuitem", { name: "Notifications: Off" }));

        expect(
            await screen.findByRole("dialog", { name: translate("notifications.dialogTitle") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("switch", { name: /Notifications on this device/ }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.sendTest") }),
        ).toBeInTheDocument();
    });

    it("moves the sound switch into the dialog instead of the menu", async () => {
        stubNotification("default");
        build();
        openMenu();

        expect(screen.queryByRole("menuitem", { name: /^Sound:/ })).toBeNull();
        fireEvent.click(screen.getByRole("menuitem", { name: "Notifications: Off" }));
        const sound = await screen.findByRole("switch", { name: /Sound/ });
        expect(sound).toBeChecked();

        fireEvent.click(sound);

        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("off");
        expect(sound).not.toBeChecked();
    });

    it("keeps notifications and sound out of the global menu", () => {
        stubNotification("default");
        build(true);
        openMenu();

        expect(screen.queryByRole("menuitem", { name: /^Notifications:/ })).toBeNull();
        expect(screen.queryByRole("menuitem", { name: /^Sound:/ })).toBeNull();
    });

    it("translates the entry and dialog in Portuguese", async () => {
        forceLocale("pt-BR");
        stubNotification("default");
        build();
        const triggerName = `${translate("shell.accountName")} · ${translate("shell.accountMenuLabel")}`;
        fireEvent.click(screen.getByRole("button", { name: triggerName }));

        const item = screen.getByRole("menuitem", {
            name: translate("shell.accountNotifications", {
                state: translate("shell.notificationsOff"),
            }),
        });
        fireEvent.click(item);

        expect(
            await screen.findByRole("dialog", {
                name: translate("notifications.dialogTitle"),
            }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("switch", {
                name: new RegExp(translate("notifications.deviceSwitch")),
            }),
        ).toBeInTheDocument();
    });

    it("keeps the menu keyboard operable with the notifications entry", async () => {
        stubNotification("default");
        build();
        openMenu();
        const menu = screen.getByRole("menu");
        expect(menu).toHaveAttribute("aria-label", "Account menu");
        expect(screen.getByRole("menuitem", { name: "Notifications: Off" })).toBeInTheDocument();

        fireEvent.keyDown(menu, { key: "Escape" });
        await waitFor(() => {
            expect(screen.queryByRole("menu")).toBeNull();
        });
    });
});
