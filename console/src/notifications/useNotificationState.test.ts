import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { base64UrlToBytes } from "../api/push";
import { FakeServer } from "../testing/server";
import { notificationPreferenceKey } from "./preferences";
import { useNotificationState } from "./useNotificationState";

const ORG = "org_1";
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";
const ENDPOINT = "https://push.example.test/subscription/1";
const CHROME_UA =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
const IOS_UA =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";

type RequestPermissionImpl = (
    callback?: (permission: NotificationPermission) => void,
) => Promise<NotificationPermission> | NotificationPermission | void;

type BrowserOptions = {
    permission?: NotificationPermission;
    requestPermission?: RequestPermissionImpl;
    secure?: boolean;
    pushManager?: boolean;
    serviceWorker?: boolean;
    notification?: boolean;
    userAgent?: string;
    brave?: boolean;
    subscribeError?: unknown;
    holdReady?: boolean;
    existingSubscription?: boolean;
};

type ShownNotification = {
    title: string;
    options?: NotificationOptions;
    onclick: (() => void) | null;
    close: ReturnType<typeof vi.fn>;
};

function setupBrowser(options: BrowserOptions = {}) {
    let permission: NotificationPermission = options.permission ?? "default";
    const order: string[] = [];
    const requestSpy = vi.fn(
        async (callback?: (value: NotificationPermission) => void): Promise<NotificationPermission> => {
            permission = "granted";
            callback?.("granted");
            return "granted";
        },
    );
    if (options.requestPermission !== undefined) {
        const custom = options.requestPermission;
        requestSpy.mockImplementation(async (callback?: (value: NotificationPermission) => void) => {
            const value = await custom(callback);
            if (value === "granted" || value === "denied" || value === "default") return value;
            return permission;
        });
    }
    const created: ShownNotification[] = [];
    class FakeNotification {
        static get permission(): NotificationPermission {
            return permission;
        }
        static requestPermission(callback?: (value: NotificationPermission) => void) {
            order.push("permission");
            return requestSpy(callback);
        }
        onclick: (() => void) | null = null;
        close = vi.fn();
        constructor(
            public title: string,
            public notificationOptions?: NotificationOptions,
        ) {
            created.push({
                title,
                options: notificationOptions,
                onclick: null,
                close: this.close,
            });
            Object.defineProperty(this, "pushRecord", { value: created[created.length - 1] });
        }
    }
    const unsubscribe = vi.fn(async () => true);
    const makeSubscription = () => ({
        endpoint: ENDPOINT,
        options: { applicationServerKey: base64UrlToBytes(VAPID_PUBLIC).buffer },
        unsubscribe,
        toJSON: () => ({
            endpoint: ENDPOINT,
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
    });
    let current: {
        endpoint: string;
        options: { applicationServerKey: ArrayBuffer };
        unsubscribe: ReturnType<typeof vi.fn>;
        toJSON: () => unknown;
    } | null = options.existingSubscription ? makeSubscription() : null;
    const subscribe = vi.fn(async () => {
        if (options.subscribeError !== undefined) throw options.subscribeError;
        current = makeSubscription();
        return current as unknown as PushSubscription;
    });
    const getSubscription = vi.fn(async () => current as unknown as PushSubscription | null);
    const registration = {
        pushManager: { subscribe, getSubscription },
    } as unknown as ServiceWorkerRegistration;
    const getRegistration = vi.fn(async () => registration);
    const register = vi.fn(async () => registration);
    let releaseReady: () => void = () => undefined;
    const ready = options.holdReady
        ? new Promise<ServiceWorkerRegistration>((resolve) => {
              releaseReady = () => resolve(registration);
          })
        : Promise.resolve(registration);
    const serviceWorker = {
        ready,
        getRegistration,
        register,
    };
    const navigatorStub = {
        userAgent: options.userAgent ?? CHROME_UA,
        brave: options.brave ? { isBrave: async () => true } : undefined,
        platform: "Linux x86_64",
        maxTouchPoints: 0,
        serviceWorker: options.serviceWorker === false ? undefined : serviceWorker,
        permissions: undefined,
    };
    vi.stubGlobal("Notification", options.notification === false ? undefined : FakeNotification);
    vi.stubGlobal("isSecureContext", options.secure !== false);
    vi.stubGlobal("PushManager", options.pushManager === false ? undefined : class PushManager {});
    vi.stubGlobal("navigator", navigatorStub);
    vi.stubGlobal("consoleHost", undefined);
    return {
        requestSpy,
        order,
        created,
        subscribe,
        getSubscription,
        unsubscribe,
        registration,
        getRegistration,
        register,
        serviceWorker,
        releaseReady: () => releaseReady(),
        setPermission(value: NotificationPermission) {
            permission = value;
        },
    };
}

function callsEnding(server: FakeServer, method: string, suffix: string) {
    return server.calls.filter((call) => call.method === method && call.url.endsWith(suffix));
}

function pushServer(
    options: {
        keyEnabled?: boolean;
        registered?: boolean;
        upsertStatus?: number;
        testStatus?: number;
        testResponse?: { delivered: boolean; status: number | null; reason: string };
    } = {},
) {
    const server = new FakeServer();
    server.respond("GET", "/push/key", {
        status: 200,
        body:
            options.keyEnabled === false
                ? { enabled: false, public_key: null }
                : { enabled: true, public_key: VAPID_PUBLIC },
    });
    server.respond("POST", "/push/subscriptions/lookup", {
        status: 200,
        body:
            options.registered === false
                ? { registered: false, id: null }
                : { registered: true, id: "sub-1" },
    });
    server.respond("POST", "/push/subscriptions/remove", { status: 204 });
    if (options.testStatus !== undefined && options.testStatus >= 400) {
        server.respond("POST", "/push/test", {
            status: options.testStatus,
            body: { code: "push_disabled", message: "off" },
        });
    } else {
        server.respond("POST", "/push/test", {
            status: 200,
            body: options.testResponse ?? { delivered: true, status: 201, reason: "ok" },
        });
    }
    if (options.upsertStatus !== undefined && options.upsertStatus >= 400) {
        server.respond("POST", "/push/subscriptions", {
            status: options.upsertStatus,
            body: { code: "internal", message: "boom" },
        });
    } else {
        server.respond("POST", "/push/subscriptions", {
            status: 201,
            body: {
                id: "sub-1",
                org_id: ORG,
                actor_id: "user:alice",
                endpoint: ENDPOINT,
                created_at: 1700000000000,
            },
        });
    }
    server.install();
    return server;
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
});

describe("capability states in the hook", () => {
    it("reports desktop-app from the bridge and enables the device preference without a prompt", async () => {
        const notify = vi.fn(async () => true);
        vi.stubGlobal("consoleHost", {
            version: 1,
            isSupported: async () => true,
            notify,
            onActivate: () => () => undefined,
        });
        const fetchSpy = vi.fn();
        vi.stubGlobal("fetch", fetchSpy);
        const { result } = renderHook(() => useNotificationState(ORG));

        expect(result.current.state).toBe("desktop-app");
        expect(fetchSpy).not.toHaveBeenCalled();
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: true,
            state: "desktop-app",
            registered: false,
            reason: null,
            hint: "unknown",
        });
        expect(window.localStorage.getItem(notificationPreferenceKey(ORG))).toBe("on");
        expect(result.current.preference).toBe("on");
        expect(fetchSpy).not.toHaveBeenCalled();
    });

    it("reports insecure outside a secure context", async () => {
        setupBrowser({ secure: false });
        const fetchSpy = vi.fn();
        vi.stubGlobal("fetch", fetchSpy);
        const { result } = renderHook(() => useNotificationState(ORG));

        expect(result.current.state).toBe("insecure");
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: false,
            state: "insecure",
            registered: false,
            reason: "not_supported",
            hint: "chromium",
        });
        expect(fetchSpy).not.toHaveBeenCalled();
    });

    it("reports unsupported when Notification is missing", async () => {
        setupBrowser({ notification: false });
        const { result } = renderHook(() => useNotificationState(ORG));
        expect(result.current.state).toBe("unsupported");
        expect(result.current.hint).toBe("chromium");
    });

    it("reports unsupported with the ios-browser hint on iOS outside a web app", async () => {
        setupBrowser({ notification: false, userAgent: IOS_UA });
        const { result } = renderHook(() => useNotificationState(ORG));
        expect(result.current.state).toBe("unsupported");
        expect(result.current.hint).toBe("ios-browser");
    });

    it("reports page-only without PushManager and enables page notifications", async () => {
        const browser = setupBrowser({ pushManager: false });
        const fetchSpy = vi.fn();
        vi.stubGlobal("fetch", fetchSpy);
        const { result } = renderHook(() => useNotificationState(ORG));

        expect(result.current.state).toBe("page-only");
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: true,
            state: "page-only",
            registered: false,
            reason: null,
            hint: "chromium",
        });
        expect(browser.requestSpy).toHaveBeenCalledOnce();
        expect(result.current.preference).toBe("on");
        expect(fetchSpy).not.toHaveBeenCalled();
    });

    it("reports page-only without a service worker", () => {
        setupBrowser({ serviceWorker: false });
        const { result } = renderHook(() => useNotificationState(ORG));
        expect(result.current.state).toBe("page-only");
    });

    it("moves to page-only when the server has no push key", async () => {
        setupBrowser();
        const server = pushServer({ keyEnabled: false });
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.state).toBe("page-only"));
        expect(result.current.serverEnabled).toBe(false);
        expect(server.callsFor("GET", "/push/key")).toHaveLength(1);
    });
});

describe("enable", () => {
    it("calls permission synchronously before awaiting anything or touching the network", async () => {
        const browser = setupBrowser();
        let resolvePermission: (permission: NotificationPermission) => void = () => undefined;
        const deferred = new Promise<NotificationPermission>((resolve) => {
            resolvePermission = resolve;
        });
        browser.requestSpy.mockImplementation(() => deferred);
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        const callsBefore = server.calls.length;
        browser.order.length = 0;
        let pending: Promise<unknown> = Promise.resolve();
        act(() => {
            pending = result.current.enable();
        });
        expect(browser.order).toEqual(["permission"]);
        expect(browser.requestSpy).toHaveBeenCalledOnce();
        expect(server.calls.length).toBe(callsBefore);
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        await act(async () => {
            resolvePermission("granted");
            await pending;
        });
        await waitFor(() => expect(result.current.registered).toBe(true));
        expect(result.current.state).toBe("push");
        expect(result.current.preference).toBe("on");
        const afterPermission = server.calls.slice(callsBefore).map((call) => `${call.method} ${call.url}`);
        expect(afterPermission).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/lookup`,
        ]);
    });

    it("supports the legacy callback permission signature", async () => {
        setupBrowser({
            permission: "default",
            requestPermission: (callback) => {
                callback?.("granted");
            },
        });
        pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: true,
            state: "push",
            registered: true,
            reason: null,
            hint: "chromium",
        });
        expect(result.current.permission).toBe("granted");
        expect(result.current.registered).toBe(true);
    });

    it("stops with denied and leaves the preference unset", async () => {
        const browser = setupBrowser({
            permission: "denied",
            requestPermission: async () => "denied" as NotificationPermission,
        });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: false,
            state: "push",
            registered: false,
            reason: "denied",
            hint: "chromium",
        });
        expect(result.current.failure).toBe("denied");
        expect(result.current.preference).toBe("unset");
        expect(window.localStorage.getItem(notificationPreferenceKey(ORG))).toBeNull();
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        expect(browser.subscribe).not.toHaveBeenCalled();
    });

    it("does not auto-subscribe on mount with granted permission and an unset preference", async () => {
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        await act(async () => {
            await Promise.resolve();
        });
        expect(result.current.state).toBe("push");
        expect(result.current.preference).toBe("unset");
        expect(result.current.registered).toBe(false);
        expect(browser.subscribe).not.toHaveBeenCalled();
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(0);
    });

    it("reports server-disabled as page-only when enabling with push off on the server", async () => {
        setupBrowser();
        const server = pushServer({ keyEnabled: false });
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.state).toBe("page-only"));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: true,
            state: "page-only",
            registered: false,
            reason: "server-disabled",
            hint: "chromium",
        });
        expect(result.current.failure).toBe("server-disabled");
        expect(result.current.preference).toBe("on");
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
    });

    it("reports a network failure from the upsert", async () => {
        const browser = setupBrowser();
        const server = pushServer({ upsertStatus: 500 });
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: false,
            state: "push",
            registered: false,
            reason: "network",
            hint: "chromium",
        });
        expect(result.current.failure).toBe("network");
        expect(result.current.preference).toBe("on");
        expect(browser.subscribe).toHaveBeenCalledOnce();
    });

    it("falls back to page-only with the brave hint when the push service rejects", async () => {
        setupBrowser({
            permission: "default",
            brave: true,
            subscribeError: new DOMException("Registration failed - push service error", "AbortError"),
        });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.enable();
        });
        expect(outcome).toEqual({
            ok: true,
            state: "page-only",
            registered: false,
            reason: "push-service-unavailable",
            hint: "brave",
        });
        expect(result.current.state).toBe("page-only");
        expect(result.current.hint).toBe("brave");
        expect(result.current.failure).toBe("push-service-unavailable");
        expect(result.current.preference).toBe("on");
    });
});

describe("reconcile", () => {
    it("reconciles on mount when the preference is on and permission is granted", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        expect(result.current.state).toBe("push");
        expect(result.current.preference).toBe("on");
        expect(browser.subscribe).toHaveBeenCalledOnce();
        expect(server.callsFor("GET", "/push/key")).toHaveLength(1);
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(1);
        expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(1);
    });

    it("reconciles again on visibilitychange without re-subscribing when the key matches", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        const keyCalls = server.callsFor("GET", "/push/key").length;
        await act(async () => {
            document.dispatchEvent(new Event("visibilitychange"));
        });
        await waitFor(() =>
            expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(2),
        );
        expect(server.callsFor("GET", "/push/key")).toHaveLength(keyCalls + 1);
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(1);
        expect(browser.subscribe).toHaveBeenCalledOnce();
    });

    it("reconciles for the new organization after an organization switch", async () => {
        window.localStorage.setItem(notificationPreferenceKey("org_1"), "on");
        window.localStorage.setItem(notificationPreferenceKey("org_2"), "on");
        setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result, rerender } = renderHook(
            ({ org }: { org: string | null }) => useNotificationState(org),
            { initialProps: { org: "org_1" as string | null } },
        );
        await waitFor(() =>
            expect(server.callsFor("POST", "/orgs/org_1/push/subscriptions/lookup")).toHaveLength(1),
        );
        rerender({ org: "org_2" });
        await waitFor(() =>
            expect(server.callsFor("POST", "/orgs/org_2/push/subscriptions/lookup")).toHaveLength(1),
        );
        expect(server.callsFor("POST", "/orgs/org_2/push/subscriptions")).toHaveLength(1);
        expect(result.current.state).toBe("push");
        expect(result.current.registered).toBe(true);
    });

    it("reconciles when permission is granted later on visibilitychange and dedupes the call", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "default" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        expect(browser.subscribe).not.toHaveBeenCalled();
        browser.setPermission("granted");
        await act(async () => {
            document.dispatchEvent(new Event("visibilitychange"));
        });
        await waitFor(() => expect(result.current.registered).toBe(true));
        expect(browser.subscribe).toHaveBeenCalledOnce();
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(1);
    });

    it("does not call the push routes when the browser has no PushManager", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        setupBrowser({ pushManager: false, permission: "granted" });
        const fetchSpy = vi.fn();
        vi.stubGlobal("fetch", fetchSpy);
        const { result } = renderHook(() => useNotificationState(ORG));
        await act(async () => {
            await Promise.resolve();
        });
        expect(result.current.state).toBe("page-only");
        expect(result.current.failure).toBeNull();
        expect(fetchSpy).not.toHaveBeenCalled();
        await act(async () => {
            document.dispatchEvent(new Event("visibilitychange"));
        });
        expect(fetchSpy).not.toHaveBeenCalled();
    });

    it("skips reconcile when the preference is unset and runs it once enabled", async () => {
        setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        let skipped: unknown;
        await act(async () => {
            skipped = await result.current.reconcile();
        });
        expect(skipped).toEqual({ ok: false, reason: "not-enabled" });
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.reconcile();
        });
        expect(outcome).toMatchObject({ ok: true, registered: true });
    });
});

describe("disable", () => {
    it("sets the preference off and removes the endpoint without unsubscribing the browser", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        expect(browser.subscribe).toHaveBeenCalledOnce();
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.disable();
        });
        expect(outcome).toEqual({ ok: true, removed: true, reason: null });
        expect(browser.unsubscribe).not.toHaveBeenCalled();
        expect(window.localStorage.getItem(notificationPreferenceKey(ORG))).toBe("off");
        expect(result.current.preference).toBe("off");
        expect(result.current.registered).toBe(false);
        const removeCalls = server.callsFor("POST", "/push/subscriptions/remove");
        expect(removeCalls).toHaveLength(1);
        expect(removeCalls[0]?.body).toEqual({ endpoint: ENDPOINT });
        expect(removeCalls[0]?.url).not.toContain(ENDPOINT);
    });
});

describe("sendTest", () => {
    it("calls the test route with the current endpoint when push is registered", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        setupBrowser({ permission: "granted" });
        const server = pushServer({
            testResponse: { delivered: true, status: 201, reason: "ok" },
        });
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest({ title: "Test", body: "Body" });
        });
        expect(outcome).toEqual({
            ok: true,
            channel: "push",
            status: 201,
            reason: "ok",
        });
        const testCalls = server.callsFor("POST", "/push/test");
        expect(testCalls).toHaveLength(1);
        expect(testCalls[0]?.body).toEqual({ endpoint: ENDPOINT });
        expect(testCalls[0]?.url).not.toContain(ENDPOINT);
    });

    it("maps a failed test push result from the server", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        setupBrowser({ permission: "granted" });
        pushServer({
            testResponse: { delivered: false, status: 410, reason: "expired" },
        });
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest({ title: "Test", body: "Body" });
        });
        expect(outcome).toEqual({
            ok: false,
            channel: "push",
            status: 410,
            reason: "expired",
        });
    });

    it("uses the local presenter when push is not available", async () => {
        const browser = setupBrowser({ pushManager: false, permission: "granted" });
        const { result } = renderHook(() => useNotificationState(ORG));
        expect(result.current.state).toBe("page-only");
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest({ title: "Test title", body: "Test body" });
        });
        expect(outcome).toEqual({ ok: true, channel: "local", status: null, reason: "ok" });
        expect(browser.created).toHaveLength(1);
        expect(browser.created[0]?.title).toBe("Test title");
        expect(browser.created[0]?.options).toMatchObject({
            body: "Test body",
            tag: "test",
        });
    });

    it("requires localized copy for a local test notification", async () => {
        setupBrowser({ pushManager: false, permission: "granted" });
        const { result } = renderHook(() => useNotificationState(ORG));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest();
        });
        expect(outcome).toEqual({
            ok: false,
            channel: "none",
            status: null,
            reason: "missing_content",
        });
    });

    it("refuses a local test notification without permission", async () => {
        setupBrowser({ pushManager: false, permission: "denied" });
        const { result } = renderHook(() => useNotificationState(ORG));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest({ title: "Test", body: "Body" });
        });
        expect(outcome).toEqual({
            ok: false,
            channel: "none",
            status: null,
            reason: "denied",
        });
    });

    it("uses the desktop bridge for a local test notification", async () => {
        const notify = vi.fn(async () => true);
        vi.stubGlobal("consoleHost", {
            version: 1,
            isSupported: async () => true,
            notify,
            onActivate: () => () => undefined,
        });
        const { result } = renderHook(() => useNotificationState(ORG));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.sendTest({ title: "Test", body: "Body" });
        });
        expect(outcome).toEqual({ ok: true, channel: "local", status: null, reason: "ok" });
        expect(notify).toHaveBeenCalledWith({
            title: "Test",
            body: "Body",
            tag: "test",
            url: "/",
            silent: false,
        });
    });
});

describe("stale and failing asynchronous operations", () => {
    it("does not write after disable while a reconcile waits for the service worker", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({
            permission: "granted",
            holdReady: true,
            existingSubscription: true,
        });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(server.callsFor("GET", "/push/key")).toHaveLength(1));
        let disableOutcome: unknown;
        await act(async () => {
            disableOutcome = await result.current.disable();
        });
        expect(disableOutcome).toEqual({ ok: true, removed: true, reason: null });
        const afterDisable = server.calls.map((call) => `${call.method} ${call.url}`);
        expect(afterDisable).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/remove`,
        ]);
        await act(async () => {
            browser.releaseReady();
            await new Promise((resolve) => setTimeout(resolve, 0));
        });
        expect(server.calls.map((call) => `${call.method} ${call.url}`)).toEqual(afterDisable);
        expect(browser.subscribe).not.toHaveBeenCalled();
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        expect(result.current.preference).toBe("off");
        expect(result.current.registered).toBe(false);
        expect(result.current.failure).toBeNull();
    });

    it("cancels the previous organization reconcile after an organization switch", async () => {
        window.localStorage.setItem(notificationPreferenceKey("org_1"), "on");
        window.localStorage.setItem(notificationPreferenceKey("org_2"), "on");
        const browser = setupBrowser({ permission: "granted", holdReady: true });
        const server = pushServer();
        const { result, rerender } = renderHook(
            ({ org }: { org: string | null }) => useNotificationState(org),
            { initialProps: { org: "org_1" as string | null } },
        );
        await waitFor(() =>
            expect(server.callsFor("GET", "/orgs/org_1/push/key")).toHaveLength(1),
        );
        rerender({ org: "org_2" });
        await waitFor(() =>
            expect(server.callsFor("GET", "/orgs/org_2/push/key")).toHaveLength(1),
        );
        await act(async () => {
            browser.releaseReady();
        });
        await waitFor(() => expect(result.current.registered).toBe(true));
        await waitFor(() =>
            expect(callsEnding(server, "POST", "/push/subscriptions/lookup").filter((call) =>
                call.url.includes("/orgs/org_2/"),
            )).toHaveLength(1),
        );
        const upserts = callsEnding(server, "POST", "/push/subscriptions");
        expect(upserts.filter((call) => call.url.includes("/orgs/org_1/"))).toHaveLength(0);
        expect(upserts.filter((call) => call.url.includes("/orgs/org_2/"))).toHaveLength(1);
        const lookups = callsEnding(server, "POST", "/push/subscriptions/lookup");
        expect(lookups.filter((call) => call.url.includes("/orgs/org_1/"))).toHaveLength(0);
        expect(result.current.serverEnabled).toBe(true);
    });

    it("keeps a removal read failure from the service worker until a retry removes the row", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        browser.getRegistration.mockRejectedValueOnce(new Error("registration read failed"));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.disable();
        });
        expect(outcome).toEqual({
            ok: false,
            removed: false,
            reason: "push-service-unavailable",
        });
        expect(result.current.preference).toBe("off");
        expect(result.current.failure).toBe("push-service-unavailable");
        expect(callsEnding(server, "POST", "/push/subscriptions/remove")).toHaveLength(0);
        await act(async () => {
            document.dispatchEvent(new Event("visibilitychange"));
        });
        await waitFor(() =>
            expect(callsEnding(server, "POST", "/push/subscriptions/remove")).toHaveLength(1),
        );
        await waitFor(() => expect(result.current.failure).toBeNull());
        expect(result.current.registered).toBe(false);
    });

    it("keeps a removal read failure from the subscription until reconcile retries", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        const server = pushServer();
        const { result } = renderHook(() => useNotificationState(ORG));
        await waitFor(() => expect(result.current.registered).toBe(true));
        browser.getSubscription.mockRejectedValueOnce(new Error("subscription read failed"));
        let outcome: unknown;
        await act(async () => {
            outcome = await result.current.disable();
        });
        expect(outcome).toEqual({
            ok: false,
            removed: false,
            reason: "push-service-unavailable",
        });
        expect(result.current.preference).toBe("off");
        expect(result.current.failure).toBe("push-service-unavailable");
        expect(callsEnding(server, "POST", "/push/subscriptions/remove")).toHaveLength(0);
        let reconciled: unknown;
        await act(async () => {
            reconciled = await result.current.reconcile();
        });
        expect(reconciled).toEqual({ ok: true, endpoint: "", id: null, registered: false });
        expect(result.current.failure).toBeNull();
        expect(callsEnding(server, "POST", "/push/subscriptions/remove")).toHaveLength(1);
    });

    it("does not let a late test push 503 mutate the next organization state", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const browser = setupBrowser({ permission: "granted" });
        pushServer({ testStatus: 503 });
        const innerFetch = globalThis.fetch;
        let releaseTest: () => void = () => undefined;
        let markTestStarted: () => void = () => undefined;
        const testStarted = new Promise<void>((resolve) => {
            markTestStarted = resolve;
        });
        const testGate = new Promise<void>((resolve) => {
            releaseTest = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                const method = (init?.method ?? "GET").toUpperCase();
                if (method === "POST" && url.endsWith("/push/test")) {
                    markTestStarted();
                    await testGate;
                }
                return innerFetch(input, init);
            }),
        );
        const { result, rerender } = renderHook(
            ({ org }: { org: string | null }) => useNotificationState(org),
            { initialProps: { org: ORG as string | null } },
        );
        await waitFor(() => expect(result.current.registered).toBe(true));
        let testPromise: Promise<unknown> = Promise.resolve();
        act(() => {
            testPromise = result.current.sendTest({ title: "Test", body: "Body" });
        });
        await testStarted;
        rerender({ org: "org_2" });
        await waitFor(() => expect(result.current.serverEnabled).toBe(true));
        expect(result.current.state).toBe("push");
        releaseTest();
        await act(async () => {
            expect(await testPromise).toEqual({
                ok: false,
                channel: "push",
                status: 503,
                reason: "server_disabled",
            });
        });
        expect(result.current.serverEnabled).toBe(true);
        expect(result.current.state).toBe("push");
        expect(browser.subscribe).toHaveBeenCalledOnce();
    });
});
