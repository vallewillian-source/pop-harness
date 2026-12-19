import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { base64UrlToBytes } from "../../api/push";
import { INBOX_SOUND_STORAGE_KEY } from "../../hooks/useInboxAlerts";
import { forceLocale, translate } from "../../i18n";
import {
    readNotificationPreference,
    writeNotificationPreference,
} from "../../notifications/preferences";
import { FakeServer } from "../../testing/server";
import { NotificationSettingsDialog } from "./NotificationSettingsDialog";

const ORG = "org_1";
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";

type CreatedNotification = { title: string; options: NotificationOptions };

function stubNotification(
    permission: NotificationPermission,
    next: NotificationPermission = permission,
) {
    const created: CreatedNotification[] = [];
    const requestPermission = vi.fn(async () => {
        FakeNotification.permission = next;
        return next;
    });
    class FakeNotification {
        static permission: NotificationPermission = permission;
        static requestPermission = requestPermission;
        onclick: (() => void) | null = null;
        close = vi.fn();
        constructor(title: string, options: NotificationOptions = {}) {
            created.push({ title, options });
        }
    }
    vi.stubGlobal("Notification", FakeNotification);
    return { requestPermission, created };
}

function stubPushSubscription() {
    const subscription = {
        endpoint: "https://push.example.test/subscription/1",
        options: { applicationServerKey: base64UrlToBytes(VAPID_PUBLIC).buffer },
        toJSON: () => ({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
        unsubscribe: vi.fn(async () => true),
    };
    const showNotification = vi.fn(async () => undefined);
    const registration = {
        pushManager: {
            getSubscription: vi.fn(async () => subscription),
            subscribe: vi.fn(async () => subscription),
        },
        showNotification,
    };
    const container = {
        ready: Promise.resolve(registration),
        getRegistration: vi.fn(async () => registration),
        register: vi.fn(async () => registration),
    };
    Object.defineProperty(window.navigator, "serviceWorker", {
        configurable: true,
        value: container,
    });
    vi.stubGlobal("PushManager", function PushManager() {
        return undefined;
    });
    return { subscription, registration, container, showNotification };
}

function pushServer() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/push/key`, {
            status: 200,
            body: { enabled: true, public_key: VAPID_PUBLIC },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`, {
            status: 200,
            body: { registered: true, id: "sub_1" },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/remove`, { status: 204 })
        .respond("POST", `/admin/v1/orgs/${ORG}/push/test`, {
            status: 200,
            body: { delivered: true, status: 201, reason: "ok" },
        })
        .install();
}

function renderDialog(onOpenChange = vi.fn()) {
    render(
        <NotificationSettingsDialog orgId={ORG} open onOpenChange={onOpenChange} />,
    );
    return { onOpenChange };
}

function deviceSwitch() {
    return screen.getByRole("switch", { name: /Notifications (on this device|in this app)/ });
}

function soundSwitch() {
    return screen.getByRole("switch", { name: /Sound/ });
}

function testButton() {
    return screen.getByRole("button", { name: translate("notifications.sendTest") });
}

beforeEach(() => {
    window.localStorage.clear();
    vi.stubGlobal("isSecureContext", true);
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    delete (window.navigator as { brave?: unknown }).brave;
});

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
    forceLocale("en-US");
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    delete (window.navigator as { brave?: unknown }).brave;
});

describe("NotificationSettingsDialog", () => {
    it("renders nothing while closed", () => {
        render(
            <NotificationSettingsDialog orgId={ORG} open={false} onOpenChange={() => undefined} />,
        );

        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("shows the active status, sends a push test and reports the result", async () => {
        stubNotification("granted");
        stubPushSubscription();
        const server = pushServer();
        writeNotificationPreference(ORG, "on");
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusActive")),
        ).toBeInTheDocument();
        expect(screen.getByText(translate("notifications.sentenceActive"))).toBeInTheDocument();
        expect(deviceSwitch()).toBeChecked();
        expect(soundSwitch()).toBeChecked();
        await waitFor(() => {
            expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(1);
        });

        fireEvent.click(testButton());

        expect(await screen.findByText(translate("notifications.testSent"))).toBeInTheDocument();
        const [call] = server.callsFor("POST", "/push/test");
        expect(call?.body).toEqual({
            endpoint: "https://push.example.test/subscription/1",
        });
    });

    it("blocks the switch in the denied state and explains how to allow", async () => {
        stubNotification("denied");
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusBlocked")),
        ).toBeInTheDocument();
        expect(deviceSwitch()).toBeDisabled();
        expect(deviceSwitch()).not.toBeChecked();
        expect(
            screen.getByText(translate("notifications.guidanceDeniedChrome")),
        ).toBeInTheDocument();

        fireEvent.click(testButton());

        expect(
            await screen.findByText(translate("notifications.testNeedsPermission")),
        ).toBeInTheDocument();
    });

    it("shows the Brave push guidance and sends a local test in page-only mode", async () => {
        const notifications = stubNotification("granted");
        vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Brave/1.68",
        );
        writeNotificationPreference(ORG, "on");
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusActivePage")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidanceBravePush")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidancePageOnly")),
        ).toBeInTheDocument();
        expect(deviceSwitch()).toBeChecked();

        fireEvent.click(testButton());

        expect(await screen.findByText(translate("notifications.testSent"))).toBeInTheDocument();
        expect(notifications.created).toHaveLength(1);
        expect(notifications.created[0]?.title).toBe(translate("notifications.testTitle"));
        expect(notifications.created[0]?.options.body).toBe(
            translate("notifications.testBody"),
        );
    });

    it("explains the insecure address and reports an unavailable test", async () => {
        stubNotification("default");
        vi.stubGlobal("isSecureContext", false);
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusInsecure")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.sentenceInsecure")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidanceInsecure")),
        ).toBeInTheDocument();
        expect(deviceSwitch()).toBeDisabled();

        fireEvent.click(testButton());

        expect(
            await screen.findByText(translate("notifications.testUnavailable")),
        ).toBeInTheDocument();
    });

    it("explains the unsupported browser and reports an unavailable test", async () => {
        vi.stubGlobal("Notification", undefined);
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusUnsupported")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidanceUnsupported")),
        ).toBeInTheDocument();
        expect(deviceSwitch()).toBeDisabled();

        fireEvent.click(testButton());

        expect(
            await screen.findByText(translate("notifications.testUnavailable")),
        ).toBeInTheDocument();
    });

    it("uses the app switch and the native bridge in the desktop app", async () => {
        const notify = vi.fn(async () => true);
        vi.stubGlobal("consoleHost", {
            version: 1,
            isSupported: async () => true,
            notify,
            onActivate: () => () => undefined,
        });
        renderDialog();

        expect(await screen.findByText(translate("notifications.statusOff"))).toBeInTheDocument();
        expect(
            screen.getByRole("switch", { name: /Notifications in this app/ }),
        ).not.toBeChecked();

        fireEvent.click(
            screen.getByRole("switch", { name: /Notifications in this app/ }),
        );

        expect(window.localStorage.getItem(`poph-console.notifications.${ORG}`)).toBe("on");
        expect(
            await screen.findByText(translate("notifications.statusActiveApp")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidanceDesktopApp")),
        ).toBeInTheDocument();

        fireEvent.click(testButton());

        expect(await screen.findByText(translate("notifications.testSent"))).toBeInTheDocument();
        expect(notify).toHaveBeenCalledWith({
            title: translate("notifications.testTitle"),
            body: translate("notifications.testBody"),
            tag: "test",
            url: "/",
            silent: false,
        });
    });

    it("turns notifications on from the switch with a synchronous permission request", async () => {
        const notification = stubNotification("default", "granted");
        renderDialog();

        expect(await screen.findByText(translate("notifications.statusOff"))).toBeInTheDocument();
        expect(deviceSwitch()).not.toBeChecked();

        fireEvent.click(deviceSwitch());

        expect(notification.requestPermission).toHaveBeenCalledTimes(1);

        expect(
            await screen.findByText(translate("notifications.statusActivePage")),
        ).toBeInTheDocument();
        expect(readNotificationPreference(ORG)).toBe("on");
        expect(deviceSwitch()).toBeChecked();
    });

    it("turns notifications off from the switch and removes the server subscription", async () => {
        stubNotification("granted");
        stubPushSubscription();
        const server = pushServer();
        writeNotificationPreference(ORG, "on");
        renderDialog();

        expect(
            await screen.findByText(translate("notifications.statusActive")),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(1);
        });

        fireEvent.click(deviceSwitch());

        await waitFor(() => {
            expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(1);
        });
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.body).toEqual({
            endpoint: "https://push.example.test/subscription/1",
        });
        expect(readNotificationPreference(ORG)).toBe("off");
        expect(
            await screen.findByText(translate("notifications.statusOff")),
        ).toBeInTheDocument();
        expect(deviceSwitch()).not.toBeChecked();
    });

    it("toggles the sound preference from the dialog", () => {
        stubNotification("default");
        renderDialog();

        expect(soundSwitch()).toBeChecked();
        fireEvent.click(soundSwitch());
        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("off");
        expect(soundSwitch()).not.toBeChecked();

        fireEvent.click(soundSwitch());
        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("on");
        expect(soundSwitch()).toBeChecked();
    });

    it("requests closing from the footer and header close buttons", () => {
        stubNotification("default");
        const { onOpenChange } = renderDialog();

        const closeButtons = screen.getAllByRole("button", {
            name: translate("notifications.close"),
        });
        expect(closeButtons.length).toBeGreaterThanOrEqual(2);
        fireEvent.click(closeButtons[closeButtons.length - 1] as HTMLElement);

        expect(onOpenChange).toHaveBeenCalledWith(false);
    });

    it("renders the Portuguese catalogue", () => {
        forceLocale("pt-BR");
        stubNotification("default");
        renderDialog();

        expect(
            screen.getByRole("dialog", { name: translate("notifications.dialogTitle") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("switch", {
                name: new RegExp(translate("notifications.deviceSwitch")),
            }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.sendTest") }),
        ).toBeInTheDocument();
    });
});
