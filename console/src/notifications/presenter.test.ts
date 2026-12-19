import { describe, expect, it, vi } from "vitest";
import type { ConsoleHostBridge, ConsoleHostNotification } from "./capability";
import {
    notificationPath,
    notificationTag,
    presentNotification,
    presenterChoice,
} from "./presenter";

function bridge() {
    const notify = vi.fn(async (_notification: ConsoleHostNotification) => true);
    const host: ConsoleHostBridge = {
        version: 1,
        isSupported: async () => true,
        notify,
        onActivate: () => () => undefined,
    };
    return { host, notify };
}

function notificationClass() {
    const instances: FakeNotification[] = [];
    class FakeNotification {
        static permission: NotificationPermission = "granted";
        static requestPermission = vi.fn(async () => "granted" as NotificationPermission);
        onclick: (() => void) | null = null;
        close = vi.fn();
        constructor(
            public title: string,
            public options?: NotificationOptions,
        ) {
            instances.push(this);
        }
    }
    return {
        instances,
        Notifications: FakeNotification as unknown as typeof Notification,
    };
}

describe("presenter choice", () => {
    it("prefers the desktop bridge over everything else", () => {
        const { host } = bridge();
        const registration = { showNotification: vi.fn() };
        const { Notifications } = notificationClass();
        expect(
            presenterChoice({
                bridge: host,
                registration: registration as unknown as ServiceWorkerRegistration,
                notifications: Notifications,
            }),
        ).toBe("bridge");
    });

    it("uses the service worker registration when it can show notifications", () => {
        const { Notifications } = notificationClass();
        const registration = { showNotification: vi.fn() };
        expect(
            presenterChoice({
                bridge: null,
                registration: registration as unknown as ServiceWorkerRegistration,
                notifications: Notifications,
            }),
        ).toBe("service-worker");
    });

    it("falls back to the Notification constructor", () => {
        const { Notifications } = notificationClass();
        expect(
            presenterChoice({ bridge: null, registration: null, notifications: Notifications }),
        ).toBe("constructor");
    });

    it("has no presenter when nothing is available", () => {
        expect(
            presenterChoice({ bridge: null, registration: null, notifications: null }),
        ).toBe("none");
    });
});

describe("tag and path", () => {
    it("tags conversation notifications with conversation:<id>", () => {
        expect(notificationTag("conv-1")).toBe("conversation:conv-1");
        expect(notificationTag(null, "test")).toBe("test");
        expect(notificationTag(null, null)).toBe("poph-console");
        expect(notificationTag("conv 1")).toBe("conversation:conv-1");
    });

    it("keeps only same-origin paths", () => {
        expect(notificationPath("/orgs/org-1/inbox/conv-1")).toBe(
            "/orgs/org-1/inbox/conv-1",
        );
        expect(notificationPath(null)).toBe("/");
        expect(notificationPath("//evil.example/path")).toBe("/");
        expect(notificationPath("https://evil.example/path")).toBe("/");
        expect(notificationPath("/\\outside.example/x")).toBe("/");
        expect(notificationPath("/\\evil")).toBe("/");
        expect(notificationPath("/\\console.example/path")).toBe("/");
        const sameOrigin = `${window.location.origin}/orgs/org-1/inbox/conv-1`;
        expect(notificationPath(sameOrigin)).toBe("/orgs/org-1/inbox/conv-1");
    });
});

describe("presentNotification", () => {
    it("delivers through the desktop bridge with conversation tag and silent flag", async () => {
        const { host, notify } = bridge();
        const { Notifications, instances } = notificationClass();
        const showNotification = vi.fn();
        const result = await presentNotification(
            {
                title: "New message",
                body: "Support · WhatsApp",
                conversationId: "conv-1",
                url: "/orgs/org-1/inbox/conv-1",
                silent: true,
            },
            {
                bridge: host,
                registration: { showNotification } as unknown as ServiceWorkerRegistration,
                notifications: Notifications,
            },
        );
        expect(result).toEqual({ channel: "bridge", delivered: true });
        expect(notify).toHaveBeenCalledWith({
            title: "New message",
            body: "Support · WhatsApp",
            tag: "conversation:conv-1",
            url: "/orgs/org-1/inbox/conv-1",
            silent: true,
        });
        expect(showNotification).not.toHaveBeenCalled();
        expect(instances).toHaveLength(0);
    });

    it("delivers through the service worker registration when the bridge is absent", async () => {
        const showNotification = vi.fn(async () => undefined);
        const { Notifications, instances } = notificationClass();
        const result = await presentNotification(
            {
                title: "New assignment",
                body: "Support",
                conversationId: "conv-2",
                url: "/orgs/org-1/inbox/conv-2",
            },
            {
                bridge: null,
                registration: { showNotification } as unknown as ServiceWorkerRegistration,
                notifications: Notifications,
            },
        );
        expect(result).toEqual({ channel: "service-worker", delivered: true });
        expect(showNotification).toHaveBeenCalledWith("New assignment", {
            body: "Support",
            tag: "conversation:conv-2",
            silent: false,
            icon: "/icons/icon-192.png",
            badge: "/icons/icon-192.png",
            data: { url: "/orgs/org-1/inbox/conv-2" },
        });
        expect(instances).toHaveLength(0);
    });

    it("constructs a page notification and focuses then navigates on click", async () => {
        const { Notifications, instances } = notificationClass();
        const order: string[] = [];
        const focusWindow = vi.fn(() => order.push("focus"));
        const navigate = vi.fn((url: string) => order.push(`navigate:${url}`));
        const result = await presentNotification(
            {
                title: "Test",
                body: "Body",
                tag: "test",
                url: "/orgs/org-1/inbox/conv-3",
                silent: true,
            },
            {
                bridge: null,
                registration: null,
                notifications: Notifications,
                focusWindow,
                navigate,
            },
        );
        expect(result).toEqual({ channel: "constructor", delivered: true });
        expect(instances).toHaveLength(1);
        const shown = instances[0];
        expect(shown?.title).toBe("Test");
        expect(shown?.options).toMatchObject({
            body: "Body",
            tag: "test",
            silent: true,
            data: { url: "/orgs/org-1/inbox/conv-3" },
        });
        expect(shown?.onclick).not.toBeNull();
        shown?.onclick?.();
        expect(order).toEqual(["focus", "navigate:/orgs/org-1/inbox/conv-3"]);
        expect(shown?.close).toHaveBeenCalledOnce();
    });

    it("returns not delivered when the bridge rejects or returns false", async () => {
        const host: ConsoleHostBridge = {
            version: 1,
            isSupported: async () => true,
            notify: vi.fn(async () => Promise.reject(new Error("blocked"))),
            onActivate: () => () => undefined,
        };
        const rejected = await presentNotification(
            { title: "T", body: "B", tag: "test" },
            { bridge: host, registration: null, notifications: null },
        );
        expect(rejected).toEqual({ channel: "bridge", delivered: false });
        const declined = await presentNotification(
            { title: "T", body: "B", tag: "test" },
            {
                bridge: { ...host, notify: vi.fn(async () => false) },
                registration: null,
                notifications: null,
            },
        );
        expect(declined).toEqual({ channel: "bridge", delivered: false });
    });

    it("returns not delivered when the presenter throws", async () => {
        const { Notifications } = notificationClass();
        const failedSw = await presentNotification(
            { title: "T", body: "B", tag: "test" },
            {
                bridge: null,
                registration: {
                    showNotification: vi.fn(async () => {
                        throw new Error("denied");
                    }),
                } as unknown as ServiceWorkerRegistration,
                notifications: Notifications,
            },
        );
        expect(failedSw).toEqual({ channel: "service-worker", delivered: false });
        const ThrowingNotification = function ThrowingNotification() {
            throw new Error("blocked");
        };
        const failedConstructor = await presentNotification(
            { title: "T", body: "B", tag: "test" },
            {
                bridge: null,
                registration: null,
                notifications: ThrowingNotification as unknown as typeof Notification,
            },
        );
        expect(failedConstructor).toEqual({ channel: "constructor", delivered: false });
        const none = await presentNotification(
            { title: "T", body: "B", tag: "test" },
            { bridge: null, registration: null, notifications: null },
        );
        expect(none).toEqual({ channel: "none", delivered: false });
    });
});
