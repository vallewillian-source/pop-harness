import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import {
    clearPushSubscriptionId,
    storedPushSubscriptionId,
    storePushSubscriptionId,
} from "../../api/push";
import { INBOX_SOUND_STORAGE_KEY } from "../../hooks/useInboxAlerts";
import { forceLocale, translate } from "../../i18n";
import { FakeServer } from "../../testing/server";
import { THEME_STORAGE_KEY, ThemeProvider } from "../../ui/theme";
import { AccountMenu } from "./AccountMenu";
import { ConsoleModeProvider } from "./mode";

const ORG = "org_1";
const PUSH_KEY_PATH = `/admin/v1/orgs/${ORG}/push/key`;
const PUSH_SUBSCRIPTIONS_PATH = `/admin/v1/orgs/${ORG}/push/subscriptions`;
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";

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

function stubServiceWorker(active: boolean) {
    let subscribed = active;
    const subscription = {
        endpoint: "https://push.example.test/subscription/1",
        toJSON: () => ({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
        unsubscribe: vi.fn(async () => {
            subscribed = false;
            return true;
        }),
    };
    const getSubscription = vi.fn(async () => (subscribed ? subscription : null));
    const subscribe = vi.fn(async () => {
        subscribed = true;
        return subscription;
    });
    const registration = { pushManager: { subscribe, getSubscription } };
    const container = {
        register: vi.fn(async () => registration),
        getRegistration: vi.fn(async () => registration),
    };
    Object.defineProperty(window.navigator, "serviceWorker", {
        configurable: true,
        value: container,
    });
    return { container, registration, subscribe, getSubscription, subscription };
}

function pushServer() {
    const server = new FakeServer()
        .respond("GET", PUSH_KEY_PATH, {
            status: 200,
            body: { enabled: true, public_key: VAPID_PUBLIC },
        })
        .respond("POST", PUSH_SUBSCRIPTIONS_PATH, {
            status: 201,
            body: {
                id: "sub_1",
                org_id: ORG,
                actor_id: "user:ana",
                endpoint: "https://push.example.test/subscription/1",
                created_at: 1,
            },
        })
        .respond("DELETE", `${PUSH_SUBSCRIPTIONS_PATH}/sub_1`, { status: 204 })
        .install();
    return server;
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
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    window.localStorage.removeItem(INBOX_SOUND_STORAGE_KEY);
    clearPushSubscriptionId(ORG);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

afterEach(() => {
    vi.unstubAllGlobals();
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    window.localStorage.removeItem(INBOX_SOUND_STORAGE_KEY);
    clearPushSubscriptionId(ORG);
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

describe("account menu sound toggle", () => {
    it("defaults to on, toggles and persists the preference", () => {
        build();
        openMenu();

        fireEvent.click(screen.getByRole("menuitem", { name: "Sound: On" }));

        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("off");
        openMenu();
        expect(screen.getByRole("menuitem", { name: "Sound: Off" })).toBeInTheDocument();

        fireEvent.click(screen.getByRole("menuitem", { name: "Sound: Off" }));
        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("on");
        openMenu();
        expect(screen.getByRole("menuitem", { name: "Sound: On" })).toBeInTheDocument();
    });

    it("starts off when the stored preference is off", () => {
        window.localStorage.setItem(INBOX_SOUND_STORAGE_KEY, "off");
        build();
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Sound: Off" })).toBeInTheDocument();
    });
});

describe("account menu notifications", () => {
    it("reports notifications as unsupported without the browser APIs", () => {
        vi.stubGlobal("Notification", undefined);
        build();
        openMenu();

        const item = screen.getByRole("menuitem", {
            name: "Notifications: Not supported by this browser",
        });
        expect(item).toBeDisabled();
    });

    it("reports notifications as blocked when the browser denied permission", async () => {
        stubNotification("denied");
        stubServiceWorker(false);
        build();
        openMenu();

        const item = await screen.findByRole("menuitem", {
            name: "Notifications: Blocked by the browser",
        });
        expect(item).toBeDisabled();
    });

    it("enables notifications, calls enablePush and remembers the subscription id", async () => {
        stubNotification("default", "granted");
        stubServiceWorker(false);
        const server = pushServer();
        build();
        openMenu();

        fireEvent.click(screen.getByRole("menuitem", { name: "Notifications: Off" }));

        await waitFor(() => {
            expect(server.callsFor("POST", "/push/subscriptions")).toHaveLength(1);
        });
        await waitFor(() => {
            expect(storedPushSubscriptionId(ORG)).toBe("sub_1");
        });
        openMenu();
        expect(
            await screen.findByRole("menuitem", { name: "Notifications: Enabled" }),
        ).toBeInTheDocument();
    });

    it("disables notifications with the stored subscription id and unsubscribes the browser", async () => {
        stubNotification("granted");
        const serviceWorker = stubServiceWorker(true);
        storePushSubscriptionId(ORG, "sub_1");
        const server = pushServer();
        build();
        openMenu();

        const item = await screen.findByRole("menuitem", { name: "Notifications: Enabled" });
        fireEvent.click(item);

        await waitFor(() => {
            expect(server.callsFor("DELETE", "/push/subscriptions/sub_1")).toHaveLength(1);
        });
        await waitFor(() => {
            expect(serviceWorker.subscription.unsubscribe).toHaveBeenCalledOnce();
        });
        expect(storedPushSubscriptionId(ORG)).toBeNull();
        openMenu();
        expect(
            await screen.findByRole("menuitem", { name: "Notifications: Off" }),
        ).toBeInTheDocument();
    });

    it("keeps notifications and sound out of the global menu", () => {
        stubNotification("default");
        stubServiceWorker(false);
        build(true);
        openMenu();

        expect(screen.queryByRole("menuitem", { name: /^Notifications:/ })).toBeNull();
        expect(screen.queryByRole("menuitem", { name: /^Sound:/ })).toBeNull();
    });

    it("translates the entries in Portuguese", () => {
        forceLocale("pt-BR");
        stubNotification("default");
        stubServiceWorker(false);
        build();
        const triggerName = `${translate("shell.accountName")} · ${translate("shell.accountMenuLabel")}`;
        fireEvent.click(screen.getByRole("button", { name: triggerName }));

        expect(
            screen.getByRole("menuitem", {
                name: translate("shell.accountNotifications", {
                    state: translate("shell.notificationsOff"),
                }),
            }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("menuitem", {
                name: translate("shell.accountSound", {
                    state: translate("shell.soundOn"),
                }),
            }),
        ).toBeInTheDocument();
    });

    it("keeps the menu keyboard operable with the notification entries", async () => {
        stubNotification("default");
        stubServiceWorker(false);
        build();
        openMenu();
        const menu = screen.getByRole("menu");
        expect(menu).toHaveAttribute("aria-label", "Account menu");
        expect(screen.getByRole("menuitem", { name: "Sound: On" })).toBeInTheDocument();
        expect(screen.getByRole("menuitem", { name: "Notifications: Off" })).toBeInTheDocument();

        fireEvent.keyDown(menu, { key: "Escape" });
        await waitFor(() => {
            expect(screen.queryByRole("menu")).toBeNull();
        });
    });
});
