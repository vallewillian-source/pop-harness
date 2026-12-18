import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { storedPushSubscriptionId } from "../../api/push";
import { translate } from "../../i18n";
import { FakeServer } from "../../testing/server";
import {
    INSTALL_DISMISSED_KEY,
    InstallBanner,
    PUSH_DISMISSED_KEY,
    PushBanner,
    type InstallPromptEvent,
} from "./PwaBanners";

const ORG = "org_1";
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

function stubServiceWorker() {
    const subscription = {
        endpoint: "https://push.example.test/subscription/1",
        toJSON: () => ({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
        unsubscribe: vi.fn(async () => true),
    };
    const subscribe = vi.fn(async () => subscription);
    const getSubscription = vi.fn(async () => null as unknown);
    const registration = { pushManager: { subscribe, getSubscription } };
    const container = {
        register: vi.fn(async () => registration),
        getRegistration: vi.fn(async () => registration),
    };
    Object.defineProperty(window.navigator, "serviceWorker", {
        configurable: true,
        value: container,
    });
    return { container, registration, subscribe, getSubscription, unsubscribe: subscription.unsubscribe };
}

function pushServer() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/push/key`, {
            status: 200,
            body: { enabled: true, public_key: VAPID_PUBLIC },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/push/subscriptions`, {
            status: 201,
            body: {
                id: "sub_1",
                org_id: ORG,
                actor_id: "user:ana",
                endpoint: "https://push.example.test/subscription/1",
                created_at: 1,
            },
        })
        .install();
}

beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
});

afterEach(() => {
    vi.unstubAllGlobals();
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    window.localStorage.clear();
    window.sessionStorage.clear();
});

describe("PushBanner", () => {
    it("stays hidden when the browser has no Notification API", () => {
        vi.stubGlobal("Notification", undefined);
        const { container } = render(<PushBanner orgId={ORG} />);
        expect(container).toBeEmptyDOMElement();
    });

    it("stays hidden when permission is already granted", () => {
        stubNotification("granted");
        const { container } = render(<PushBanner orgId={ORG} />);
        expect(container).toBeEmptyDOMElement();
    });

    it("stays hidden when dismissed", () => {
        stubNotification("default");
        window.localStorage.setItem(PUSH_DISMISSED_KEY, "true");
        const { container } = render(<PushBanner orgId={ORG} />);
        expect(container).toBeEmptyDOMElement();
    });

    it("shows the prompt, enables push and stores the subscription id", async () => {
        const notification = stubNotification("default", "granted");
        const serviceWorker = stubServiceWorker();
        const server = pushServer();

        render(<PushBanner orgId={ORG} />);

        expect(screen.getByText(translate("pwa.pushPrompt"))).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: translate("pwa.pushEnable") }));

        await waitFor(() => {
            expect(server.callsFor("POST", "/push/subscriptions")).toHaveLength(1);
        });
        await waitFor(() => {
            expect(screen.queryByText(translate("pwa.pushPrompt"))).toBeNull();
        });
        expect(notification.requestPermission).toHaveBeenCalledOnce();
        expect(serviceWorker.container.register).toHaveBeenCalledOnce();
        expect(storedPushSubscriptionId(ORG)).toBe("sub_1");
    });

    it("shows the blocked message without an action when permission is denied", () => {
        stubNotification("denied");
        render(<PushBanner orgId={ORG} />);

        expect(screen.getByText(translate("pwa.pushDenied"))).toBeInTheDocument();
        expect(
            screen.queryByRole("button", { name: translate("pwa.pushEnable") }),
        ).toBeNull();
    });

    it("dismisses the prompt and remembers it", async () => {
        stubNotification("default");
        render(<PushBanner orgId={ORG} />);

        fireEvent.click(screen.getByRole("button", { name: translate("pwa.dismiss") }));

        await waitFor(() => {
            expect(screen.queryByText(translate("pwa.pushPrompt"))).toBeNull();
        });
        expect(window.localStorage.getItem(PUSH_DISMISSED_KEY)).toBe("true");
    });
});

describe("InstallBanner", () => {
    it("stays hidden until the browser announces the install prompt", () => {
        const { container } = render(<InstallBanner />);
        expect(container).toBeEmptyDOMElement();
    });

    it("installs and dismisses the prompt once accepted", async () => {
        render(<InstallBanner />);
        const prompt = vi.fn(async () => undefined);
        const event = new Event("beforeinstallprompt", { cancelable: true }) as InstallPromptEvent;
        event.prompt = prompt;
        event.userChoice = Promise.resolve({ outcome: "accepted", platform: "web" });

        act(() => {
            window.dispatchEvent(event);
        });

        expect(screen.getByText(translate("pwa.installPrompt"))).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: translate("pwa.installAction") }));

        await waitFor(() => {
            expect(screen.queryByText(translate("pwa.installPrompt"))).toBeNull();
        });
        expect(prompt).toHaveBeenCalledOnce();
        expect(window.localStorage.getItem(INSTALL_DISMISSED_KEY)).toBe("true");
    });
});
