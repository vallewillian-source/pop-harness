import { afterEach, describe, expect, it, vi } from "vitest";
import {
    base64UrlToBytes,
    clearPushSubscriptionId,
    disablePush,
    enablePush,
    fetchPushKey,
    pushKeyPath,
    pushSubscriptionPath,
    registerPushSubscription,
    removePushSubscription,
    SERVICE_WORKER_PATH,
    SERVICE_WORKER_SCOPE,
    storedPushSubscriptionId,
    storePushSubscriptionId,
    subscriptionPayload,
} from "./push";
import { FakeServer, apiError } from "../testing/server";

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
});

const ORG = "org-1";
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";

function browserSubscription() {
    return {
        endpoint: "https://push.example.test/subscription/1",
        toJSON: () => ({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
    } as unknown as PushSubscription;
}

function registration(subscription: PushSubscription | null = null) {
    const subscribe = vi.fn(async () => browserSubscription());
    const getSubscription = vi.fn(async () => subscription);
    return {
        registration: {
            pushManager: { subscribe, getSubscription },
        } as unknown as ServiceWorkerRegistration,
        subscribe,
        getSubscription,
    };
}

describe("paths", () => {
    it("encodes the organization and the subscription id", () => {
        expect(pushKeyPath("org with space")).toBe(
            "/admin/v1/orgs/org%20with%20space/push/key",
        );
        expect(pushSubscriptionPath("org/1", "id/2")).toBe(
            "/admin/v1/orgs/org%2F1/push/subscriptions/id%2F2",
        );
    });
});

describe("subscription storage", () => {
    it("remembers the subscription id per organization in session storage", () => {
        expect(storedPushSubscriptionId("org-1")).toBeNull();

        storePushSubscriptionId("org-1", "sub-1");
        storePushSubscriptionId("org-2", "sub-2");

        expect(storedPushSubscriptionId("org-1")).toBe("sub-1");
        expect(storedPushSubscriptionId("org-2")).toBe("sub-2");

        clearPushSubscriptionId("org-1");
        expect(storedPushSubscriptionId("org-1")).toBeNull();
        expect(storedPushSubscriptionId("org-2")).toBe("sub-2");
    });
});

describe("fetchPushKey", () => {
    it("reads the VAPID public key the server publishes", async () => {
        const server = new FakeServer()
            ["respond"]("GET", "/push/key", {
                status: 200,
                "body": { enabled: true, public_key: VAPID_PUBLIC },
            })
            ["install"]();

        const key = await fetchPushKey(ORG);

        expect(key).toEqual({ enabled: true, public_key: VAPID_PUBLIC });
        expect(server["callsFor"]("GET", `/admin/v1/orgs/${ORG}/push/key`)).toHaveLength(1);
    });

    it("reports push off when the server has no VAPID key pair", async () => {
        new FakeServer()
            ["respond"]("GET", "/push/key", {
                status: 200,
                "body": { enabled: false, public_key: null },
            })
            ["install"]();

        const key = await fetchPushKey(ORG);

        expect(key).toEqual({ enabled: false, public_key: null });
    });
});

describe("subscriptions", () => {
    it("registers the browser subscription with endpoint and keys", async () => {
        const server = new FakeServer()
            ["respond"]("POST", "/push/subscriptions", {
                status: 201,
                "body": {
                    id: "subscription-1",
                    org_id: ORG,
                    actor_id: "user:alice",
                    endpoint: "https://push.example.test/subscription/1",
                    created_at: 1700000000000,
                },
            })
            ["install"]();

        const saved = await registerPushSubscription(ORG, {
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        });

        expect(saved.id).toBe("subscription-1");
        const [call] = server["callsFor"]("POST", "/push/subscriptions");
        expect(call?.["body"]).toEqual({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        });
    });

    it("removes the subscription by id", async () => {
        const server = new FakeServer()
            ["respond"]("DELETE", "/push/subscriptions/subscription-1", {
                status: 204,
            })
            ["install"]();

        await removePushSubscription(ORG, "subscription-1");

        expect(
            server["callsFor"]("DELETE", "/push/subscriptions/subscription-1"),
        ).toHaveLength(1);
    });

    it("keeps the API error when the subscription does not belong to the actor", async () => {
        new FakeServer()
            ["respond"](
                "DELETE",
                "/push/subscriptions/subscription-1",
                apiError(404, "not_found", "push subscription not found"),
            )
            ["install"]();

        await expect(removePushSubscription(ORG, "subscription-1")).rejects.toMatchObject({
            status: 404,
            code: "not_found",
        });
    });
});

describe("browser subscription", () => {
    it("decodes the VAPID public key from base64url", () => {
        const bytes = base64UrlToBytes(VAPID_PUBLIC);

        expect(bytes).toHaveLength(65);
        expect(bytes[0]).toBe(0x04);
    });

    it("turns a PushSubscription into the body the API expects", () => {
        expect(subscriptionPayload(browserSubscription())).toEqual({
            endpoint: "https://push.example.test/subscription/1",
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        });
    });

    it("does nothing when the server has no key pair", async () => {
        new FakeServer()
            ["respond"]("GET", "/push/key", {
                status: 200,
                "body": { enabled: false, public_key: null },
            })
            ["install"]();
        const container = { register: vi.fn() } as unknown as ServiceWorkerContainer;

        const saved = await enablePush(ORG, { serviceWorker: container });

        expect(saved).toBeNull();
        expect(container.register).not.toHaveBeenCalled();
    });

    it("registers the service worker at the root and sends the new subscription", async () => {
        const { registration: active, subscribe } = registration();
        const container = {
            register: vi.fn(async () => active),
        } as unknown as ServiceWorkerContainer;
        const server = new FakeServer()
            ["respond"]("GET", "/push/key", {
                status: 200,
                "body": { enabled: true, public_key: VAPID_PUBLIC },
            })
            ["respond"]("POST", "/push/subscriptions", {
                status: 201,
                "body": {
                    id: "subscription-1",
                    org_id: ORG,
                    actor_id: "user:alice",
                    endpoint: "https://push.example.test/subscription/1",
                    created_at: 1700000000000,
                },
            })
            ["install"]();

        const saved = await enablePush(ORG, {
            serviceWorker: container,
            notification: { permission: "granted", requestPermission: vi.fn() },
        });

        expect(saved?.id).toBe("subscription-1");
        expect(container.register).toHaveBeenCalledWith(SERVICE_WORKER_PATH, {
            scope: SERVICE_WORKER_SCOPE,
        });
        expect(subscribe).toHaveBeenCalledWith(
            expect.objectContaining({ userVisibleOnly: true }),
        );
        expect(server["callsFor"]("POST", "/push/subscriptions")).toHaveLength(1);
    });

    it("asks for permission and stops when it is denied", async () => {
        const { registration: active } = registration();
        const container = {
            register: vi.fn(async () => active),
        } as unknown as ServiceWorkerContainer;
        new FakeServer()
            ["respond"]("GET", "/push/key", {
                status: 200,
                "body": { enabled: true, public_key: VAPID_PUBLIC },
            })
            ["install"]();

        const saved = await enablePush(ORG, {
            serviceWorker: container,
            notification: {
                permission: "default",
                requestPermission: vi.fn(
                    async (): Promise<NotificationPermission> => "denied",
                ),
            },
        });

        expect(saved).toBeNull();
    });

    it("removes the stored subscription and unsubscribes the browser", async () => {
        const subscription = browserSubscription();
        const unsubscribe = vi.fn(async () => true);
        Object.assign(subscription, { unsubscribe });
        const { registration: active } = registration(subscription);
        new FakeServer()
            ["respond"]("DELETE", "/push/subscriptions/subscription-1", {
                status: 204,
            })
            ["install"]();

        await disablePush(ORG, "subscription-1", active);

        expect(unsubscribe).toHaveBeenCalledOnce();
    });
});
