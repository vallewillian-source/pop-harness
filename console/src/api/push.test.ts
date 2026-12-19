import { afterEach, describe, expect, it, vi } from "vitest";
import {
    base64UrlToBytes,
    fetchPushKey,
    lookupPushSubscription,
    pushKeyPath,
    pushSubscriptionLookupPath,
    pushSubscriptionPath,
    pushSubscriptionRemovePath,
    pushSubscriptionsPath,
    pushTestPath,
    registerPushSubscription,
    removePushSubscription,
    removePushSubscriptionByEndpoint,
    sameApplicationServerKey,
    sendTestPush,
    subscriptionMatchesServerKey,
    subscriptionPayload,
} from "./push";
import { FakeServer, apiError } from "../testing/server";

afterEach(() => {
    vi.unstubAllGlobals();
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

describe("paths", () => {
    it("encodes the organization and the subscription id", () => {
        expect(pushKeyPath("org with space")).toBe(
            "/admin/v1/orgs/org%20with%20space/push/key",
        );
        expect(pushSubscriptionPath("org/1", "id/2")).toBe(
            "/admin/v1/orgs/org%2F1/push/subscriptions/id%2F2",
        );
    });

    it("builds lookup, remove by endpoint and test paths without the endpoint", () => {
        expect(pushSubscriptionLookupPath("org/1")).toBe(
            "/admin/v1/orgs/org%2F1/push/subscriptions/lookup",
        );
        expect(pushSubscriptionRemovePath("org/1")).toBe(
            "/admin/v1/orgs/org%2F1/push/subscriptions/remove",
        );
        expect(pushTestPath("org/1")).toBe("/admin/v1/orgs/org%2F1/push/test");
        expect(pushSubscriptionsPath("org/1")).toBe("/admin/v1/orgs/org%2F1/push/subscriptions");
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

});

describe("subscription lookup, remove by endpoint and test push", () => {
    const ENDPOINT = "https://push.example.test/subscription/capability-secret";

    it("looks up the actor subscription by endpoint in the request body only", async () => {
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/lookup", {
                status: 200,
                body: { registered: true, id: "subscription-1" },
            })
            ["install"]();

        const result = await lookupPushSubscription(ORG, ENDPOINT);

        expect(result).toEqual({ registered: true, id: "subscription-1" });
        const [call] = server["callsFor"]("POST", "/push/subscriptions/lookup");
        expect(call?.["body"]).toEqual({ endpoint: ENDPOINT });
        expect(call?.url).not.toContain(ENDPOINT);
    });

    it("reports an absent subscription from lookup", async () => {
        new FakeServer()
            .respond("POST", "/push/subscriptions/lookup", {
                status: 200,
                body: { registered: false, id: null },
            })
            ["install"]();

        await expect(lookupPushSubscription(ORG, ENDPOINT)).resolves.toEqual({
            registered: false,
            id: null,
        });
    });

    it("removes the actor subscription in the organization by endpoint", async () => {
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            ["install"]();

        await removePushSubscriptionByEndpoint(ORG, ENDPOINT);

        const [call] = server["callsFor"]("POST", "/push/subscriptions/remove");
        expect(call?.["body"]).toEqual({ endpoint: ENDPOINT });
        expect(call?.url).not.toContain(ENDPOINT);
    });

    it("sends a test push and returns the server result", async () => {
        const server = new FakeServer()
            .respond("POST", "/push/test", {
                status: 200,
                body: { delivered: true, status: 201, reason: "ok" },
            })
            ["install"]();

        const result = await sendTestPush(ORG, ENDPOINT);

        expect(result).toEqual({ delivered: true, status: 201, reason: "ok" });
        const [call] = server["callsFor"]("POST", "/push/test");
        expect(call?.["body"]).toEqual({ endpoint: ENDPOINT });
        expect(call?.url).not.toContain(ENDPOINT);
    });

    it("maps a test push failure reason from the server", async () => {
        new FakeServer()
            .respond("POST", "/push/test", {
                status: 200,
                body: { delivered: false, status: 410, reason: "expired" },
            })
            ["install"]();

        await expect(sendTestPush(ORG, ENDPOINT)).resolves.toEqual({
            delivered: false,
            status: 410,
            reason: "expired",
        });
    });

    it("surfaces the server error when the test push is throttled", async () => {
        new FakeServer()
            .respond("POST", "/push/test", {
                status: 429,
                body: { code: "rate_limited", message: "slow down" },
            })
            ["install"]();

        await expect(sendTestPush(ORG, ENDPOINT)).rejects.toMatchObject({ status: 429 });
    });
});

describe("application server key comparison", () => {
    function encodeBase64Url(bytes: Uint8Array): string {
        let raw = "";
        for (const byte of bytes) raw += String.fromCharCode(byte);
        return btoa(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    }

    it("matches the subscription key with the URL-safe base64 server key", () => {
        const bytes = base64UrlToBytes(VAPID_PUBLIC);
        expect(sameApplicationServerKey(bytes.buffer, VAPID_PUBLIC)).toBe(true);
        expect(
            sameApplicationServerKey(
                bytes.buffer,
                `${VAPID_PUBLIC}${"=".repeat((4 - (VAPID_PUBLIC.length % 4)) % 4)}`,
            ),
        ).toBe(true);
        expect(sameApplicationServerKey(new Uint8Array(bytes), VAPID_PUBLIC)).toBe(true);
    });

    it("rejects a different, empty or missing key", () => {
        const other = encodeBase64Url(Uint8Array.from([4, 1, 2, 3]));
        expect(sameApplicationServerKey(base64UrlToBytes(VAPID_PUBLIC).buffer, other)).toBe(false);
        expect(sameApplicationServerKey(null, VAPID_PUBLIC)).toBe(false);
        expect(sameApplicationServerKey(undefined, VAPID_PUBLIC)).toBe(false);
        expect(sameApplicationServerKey(new ArrayBuffer(0), VAPID_PUBLIC)).toBe(false);
    });

    it("compares a PushSubscription options key", () => {
        const bytes = base64UrlToBytes(VAPID_PUBLIC);
        const subscription = {
            options: { applicationServerKey: bytes.buffer },
        } as unknown as Pick<PushSubscription, "options">;
        expect(subscriptionMatchesServerKey(subscription, VAPID_PUBLIC)).toBe(true);
        expect(subscriptionMatchesServerKey(null, VAPID_PUBLIC)).toBe(false);
    });
});
