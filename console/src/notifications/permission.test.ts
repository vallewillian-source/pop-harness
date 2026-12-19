import { describe, expect, it, vi } from "vitest";
import {
    currentNotificationPermission,
    observeNotificationPermission,
    requestNotificationPermission,
} from "./permission";

describe("requestNotificationPermission", () => {
    it("calls requestPermission synchronously before returning the promise", async () => {
        let resolvePermission: (permission: NotificationPermission) => void = () => undefined;
        const requestPermission = vi.fn(
            () =>
                new Promise<NotificationPermission>((resolve) => {
                    resolvePermission = resolve;
                }),
        );
        const pending = requestNotificationPermission({
            permission: "default",
            requestPermission,
        });
        expect(requestPermission).toHaveBeenCalledTimes(1);
        expect(requestPermission).toHaveBeenCalledWith(expect.any(Function));
        resolvePermission("granted");
        await expect(pending).resolves.toBe("granted");
    });

    it("supports the Promise signature", async () => {
        const source = {
            permission: "default" as NotificationPermission,
            requestPermission: vi.fn(async () => "granted" as NotificationPermission),
        };
        await expect(requestNotificationPermission(source)).resolves.toBe("granted");
        expect(source.requestPermission).toHaveBeenCalledTimes(1);
    });

    it("supports the legacy callback signature", async () => {
        const source = {
            permission: "default" as NotificationPermission,
            requestPermission: vi.fn((callback?: (permission: NotificationPermission) => void) => {
                callback?.("granted");
            }),
        };
        await expect(requestNotificationPermission(source)).resolves.toBe("granted");
        expect(source.requestPermission).toHaveBeenCalledTimes(1);
    });

    it("supports a legacy callback resolved asynchronously", async () => {
        const source = {
            permission: "default" as NotificationPermission,
            requestPermission: vi.fn((callback?: (permission: NotificationPermission) => void) => {
                setTimeout(() => callback?.("denied"), 0);
            }),
        };
        await expect(requestNotificationPermission(source)).resolves.toBe("denied");
    });

    it("settles once when the browser calls the callback and resolves the promise", async () => {
        const requestPermission = vi.fn((callback?: (permission: NotificationPermission) => void) => {
            callback?.("denied");
            return Promise.resolve<NotificationPermission>("granted");
        });
        await expect(
            requestNotificationPermission({
                permission: "default",
                requestPermission,
            }),
        ).resolves.toBe("denied");
        expect(requestPermission).toHaveBeenCalledTimes(1);
    });

    it("keeps the current permission when the browser rejects", async () => {
        await expect(
            requestNotificationPermission({
                permission: "denied",
                requestPermission: vi.fn(async () => {
                    throw new Error("refused");
                }),
            }),
        ).resolves.toBe("denied");
    });

    it("falls back to the current permission when the API is missing", async () => {
        await expect(requestNotificationPermission(null)).resolves.toBe("default");
        expect(currentNotificationPermission({ permission: "granted" })).toBe("granted");
        expect(currentNotificationPermission({})).toBe("default");
    });
});

describe("observeNotificationPermission", () => {
    function permissionStatus(initial: PermissionState) {
        let state = initial;
        const listeners = new Set<() => void>();
        const status = {
            get state() {
                return state;
            },
            addEventListener: vi.fn((_type: string, listener: () => void) => {
                listeners.add(listener);
            }),
            removeEventListener: vi.fn((_type: string, listener: () => void) => {
                listeners.delete(listener);
            }),
        };
        return {
            status: status as unknown as PermissionStatus,
            listeners,
            set(next: PermissionState) {
                state = next;
                for (const listener of listeners) listener();
            },
        };
    }

    it("tracks permission change events when the Permissions API is available", async () => {
        const source = permissionStatus("prompt");
        const listener = vi.fn();
        const dispose = observeNotificationPermission(listener, {
            notifications: { permission: "default" },
            permissions: { query: vi.fn(async () => source.status) },
            document: null,
        });
        await Promise.resolve();
        await Promise.resolve();
        source.set("granted");
        expect(listener).toHaveBeenLastCalledWith("granted");
        source.set("denied");
        expect(listener).toHaveBeenLastCalledWith("denied");
        source.set("prompt");
        expect(listener).toHaveBeenLastCalledWith("default");
        dispose();
        expect(source.status.removeEventListener).toHaveBeenCalledWith(
            "change",
            expect.any(Function),
        );
        source.set("granted");
        expect(listener).toHaveBeenCalledTimes(3);
    });

    it("re-reads permission on visibilitychange when the Permissions API is missing", () => {
        const notifications = { permission: "default" as NotificationPermission };
        const listener = vi.fn();
        const dispose = observeNotificationPermission(listener, {
            notifications,
            permissions: null,
            document,
        });
        notifications.permission = "granted";
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenLastCalledWith("granted");
        notifications.permission = "denied";
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenLastCalledWith("denied");
        dispose();
        notifications.permission = "granted";
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenCalledTimes(2);
    });

    it("falls back to visibilitychange when permissions.query rejects", async () => {
        const notifications = { permission: "default" as NotificationPermission };
        const listener = vi.fn();
        const dispose = observeNotificationPermission(listener, {
            notifications,
            permissions: { query: vi.fn(async () => Promise.reject(new Error("unsupported"))) },
            document,
        });
        await new Promise((resolve) => setTimeout(resolve, 0));
        notifications.permission = "granted";
        document.dispatchEvent(new Event("visibilitychange"));
        expect(listener).toHaveBeenLastCalledWith("granted");
        dispose();
    });
});
