import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, setToken } from "../api/client";
import { base64UrlToBytes } from "../api/push";
import { FakeServer, apiError } from "../testing/server";
import {
    classifyRegistrationError,
    readCurrentPushEndpoint,
    readServiceWorkerRegistration,
    reconcilePushRegistration,
    registerForPush,
    removePushRegistration,
    removePushSubscriptionForSignOut,
    waitForServiceWorkerRegistration,
} from "./registration";
import { notificationPreferenceKey } from "./preferences";

const ORG = "org_1";
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";
const ENDPOINT = "https://push.example.test/subscription/1";
const NEW_ENDPOINT = "https://push.example.test/subscription/2";

type FakeSubscription = PushSubscription & { unsubscribe: ReturnType<typeof vi.fn> };

function keyBuffer(key = VAPID_PUBLIC): ArrayBuffer {
    return base64UrlToBytes(key).buffer;
}

function browserSubscription(
    options: {
        endpoint?: string;
        key?: ArrayBuffer | null;
        unsubscribe?: ReturnType<typeof vi.fn>;
    } = {},
): FakeSubscription {
    const endpoint = options.endpoint ?? ENDPOINT;
    const key = options.key === undefined ? keyBuffer() : options.key;
    const unsubscribe = options.unsubscribe ?? vi.fn(async () => true);
    return {
        endpoint,
        options: { applicationServerKey: key },
        unsubscribe,
        toJSON: () => ({ endpoint, keys: { p256dh: "p256dh-value", auth: "auth-value" } }),
    } as unknown as FakeSubscription;
}

function fakeRegistration(
    existing: FakeSubscription | null,
    subscribeResult: FakeSubscription | (() => FakeSubscription),
) {
    let current = existing;
    const subscribe = vi.fn(async () => {
        const result = typeof subscribeResult === "function" ? subscribeResult() : subscribeResult;
        current = result;
        return result;
    });
    const getSubscription = vi.fn(async () => current);
    const registration = {
        pushManager: { subscribe, getSubscription },
    } as unknown as ServiceWorkerRegistration;
    return { registration, subscribe, getSubscription };
}

function fakeContainer(registration: ServiceWorkerRegistration) {
    const getRegistration = vi.fn(async () => registration);
    const register = vi.fn(async () => registration);
    const container = {
        ready: Promise.resolve(registration),
        getRegistration,
        register,
    } as unknown as ServiceWorkerContainer;
    return { container, getRegistration, register };
}

function callsEnding(server: FakeServer, method: string, suffix: string) {
    return server.calls.filter((call) => call.method === method && call.url.endsWith(suffix));
}

function keyRoute(server: FakeServer, enabled = true) {
    return server.respond("GET", "/push/key", {
        status: 200,
        body: enabled
            ? { enabled: true, public_key: VAPID_PUBLIC }
            : { enabled: false, public_key: null },
    });
}

function lookupRoute(server: FakeServer, response: { registered: boolean; id: string | null }) {
    return server.respond("POST", "/push/subscriptions/lookup", {
        status: 200,
        body: response,
    });
}

function upsertRoute(server: FakeServer, endpoint = ENDPOINT) {
    return server.respond("POST", "/push/subscriptions", {
        status: 201,
        body: {
            id: "sub-1",
            org_id: ORG,
            actor_id: "user:alice",
            endpoint,
            created_at: 1700000000000,
        },
    });
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
});

describe("registerForPush", () => {
    it("subscribes, upserts and looks up the new subscription with serviceWorker.ready", async () => {
        const created = browserSubscription();
        const { registration, subscribe, getSubscription } = fakeRegistration(null, created);
        const { container, register } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-1" });
        upsertRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container, hint: "chromium" });

        expect(outcome).toEqual({
            ok: true,
            endpoint: ENDPOINT,
            id: "sub-1",
            registered: true,
        });
        expect(register).not.toHaveBeenCalled();
        expect(getSubscription).toHaveBeenCalledOnce();
        expect(subscribe).toHaveBeenCalledWith({
            userVisibleOnly: true,
            applicationServerKey: base64UrlToBytes(VAPID_PUBLIC),
        });
        expect(server.calls.map((call) => `${call.method} ${call.url}`)).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/lookup`,
        ]);
        const [, upsert, lookup] = server.calls;
        expect(upsert?.body).toEqual({
            endpoint: ENDPOINT,
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        });
        expect(lookup?.body).toEqual({ endpoint: ENDPOINT });
        expect(upsert?.url).not.toContain(ENDPOINT);
        expect(lookup?.url).not.toContain(ENDPOINT);
    });

    it("reuses a subscription whose key matches and skips the upsert when lookup confirms it", async () => {
        const existing = browserSubscription();
        const { registration, subscribe } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-existing" });
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({
            ok: true,
            endpoint: ENDPOINT,
            id: "sub-existing",
            registered: true,
        });
        expect(subscribe).not.toHaveBeenCalled();
        expect(existing.unsubscribe).not.toHaveBeenCalled();
        expect(callsEnding(server, "POST", "/push/subscriptions")).toHaveLength(0);
        expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(1);
    });

    it("upserts a reused subscription when lookup says the server row is missing", async () => {
        const existing = browserSubscription();
        const { registration, subscribe } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        let lookups = 0;
        const server = new FakeServer();
        keyRoute(server);
        server.respond("POST", "/push/subscriptions/lookup", () => {
            lookups += 1;
            if (lookups === 1) {
                return { status: 200, body: { registered: false, id: null } };
            }
            return { status: 200, body: { registered: true, id: "sub-restored" } };
        });
        upsertRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({
            ok: true,
            endpoint: ENDPOINT,
            id: "sub-restored",
            registered: true,
        });
        expect(subscribe).not.toHaveBeenCalled();
        expect(existing.unsubscribe).not.toHaveBeenCalled();
        expect(server.calls.map((call) => `${call.method} ${call.url}`)).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/lookup`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/lookup`,
        ]);
    });

    it("unsubscribes and subscribes again when the stored key differs from the server key", async () => {
        const order: string[] = [];
        const unsubscribe = vi.fn(async () => {
            order.push("unsubscribe");
            return true;
        });
        const existing = browserSubscription({
            key: Uint8Array.from([4, 9, 9, 9]).buffer,
            unsubscribe,
        });
        const fresh = browserSubscription({
            endpoint: NEW_ENDPOINT,
            key: keyBuffer(),
        });
        const subscribe = vi.fn(async () => {
            order.push("subscribe");
            return fresh;
        });
        const getSubscription = vi.fn(async () => existing);
        const registration = {
            pushManager: { subscribe, getSubscription },
        } as unknown as ServiceWorkerRegistration;
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-new" });
        upsertRoute(server, NEW_ENDPOINT);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({
            ok: true,
            endpoint: NEW_ENDPOINT,
            id: "sub-new",
            registered: true,
        });
        expect(order).toEqual(["unsubscribe", "subscribe"]);
        expect(unsubscribe).toHaveBeenCalledOnce();
        expect(subscribe).toHaveBeenCalledWith({
            userVisibleOnly: true,
            applicationServerKey: base64UrlToBytes(VAPID_PUBLIC),
        });
        expect(server.calls.map((call) => `${call.method} ${call.url}`)).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions`,
            `POST /admin/v1/orgs/${ORG}/push/subscriptions/lookup`,
        ]);
        expect(server.calls[1]?.body).toEqual({
            endpoint: NEW_ENDPOINT,
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        });
    });

    it("reports server-disabled without touching the browser subscription", async () => {
        const { registration, subscribe } = fakeRegistration(null, browserSubscription());
        const { container, getRegistration } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server, false);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "server-disabled" });
        expect(subscribe).not.toHaveBeenCalled();
        expect(getRegistration).not.toHaveBeenCalled();
        expect(server.callsFor("POST", "/push/subscriptions/lookup")).toHaveLength(0);
    });

    it("reports push-service-unavailable with the brave hint on AbortError", async () => {
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => null),
                subscribe: vi.fn(async () => {
                    throw new DOMException("Registration failed - push service error", "AbortError");
                }),
            },
        } as unknown as ServiceWorkerRegistration;
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container, hint: "brave" });

        expect(outcome).toEqual({
            ok: false,
            reason: "push-service-unavailable",
            hint: "brave",
        });
    });

    it("omits the hint for non-Brave push service failures", async () => {
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => null),
                subscribe: vi.fn(async () => {
                    throw new DOMException("Registration failed - push service error", "AbortError");
                }),
            },
        } as unknown as ServiceWorkerRegistration;
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container, hint: "firefox" });

        expect(outcome).toEqual({ ok: false, reason: "push-service-unavailable" });
    });

    it("reports denied when the browser refuses permission to subscribe", async () => {
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => null),
                subscribe: vi.fn(async () => {
                    throw new DOMException("Registration failed - permission denied", "NotAllowedError");
                }),
            },
        } as unknown as ServiceWorkerRegistration;
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container, hint: "chromium" });

        expect(outcome).toEqual({ ok: false, reason: "denied" });
    });

    it("reports network when the server upsert fails", async () => {
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-1" });
        server.respond("POST", "/admin/v1/orgs/org_1/push/subscriptions", {
            status: 500,
            body: { code: "internal", message: "boom" },
        });
        server.install();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "network" });
    });

    it("reports server-disabled when the key route answers push_disabled", async () => {
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container } = fakeContainer(registration);
        new FakeServer()
            .respond(
                "GET",
                "/push/key",
                apiError(503, "push_disabled", "Web Push is off"),
            )
            ["install"]();

        const outcome = await registerForPush(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "server-disabled" });
    });

    it("reports push-service-unavailable when the service worker is not ready", async () => {
        const registration = { pushManager: {} } as unknown as ServiceWorkerRegistration;
        const container = {
            ready: Promise.reject(new Error("no worker")),
            getRegistration: vi.fn(async () => undefined),
            register: vi.fn(),
        } as unknown as ServiceWorkerContainer;
        const server = new FakeServer();
        keyRoute(server);
        server.install();

        const outcome = await registerForPush(ORG, {
            serviceWorker: container,
            hint: "brave",
        });

        expect(outcome).toEqual({
            ok: false,
            reason: "push-service-unavailable",
            hint: "brave",
        });
        expect(registration.pushManager).toBeDefined();
    });
});

describe("classifyRegistrationError", () => {
    it("maps each browser failure class", () => {
        expect(
            classifyRegistrationError(
                new DOMException("Registration failed - push service error", "AbortError"),
                "brave",
            ),
        ).toEqual({ reason: "push-service-unavailable", hint: "brave" });
        expect(
            classifyRegistrationError(new DOMException("nope", "NotAllowedError"), "chromium"),
        ).toEqual({ reason: "denied" });
        expect(
            classifyRegistrationError(new DOMException("nope", "SecurityError"), "chromium"),
        ).toEqual({ reason: "denied" });
        expect(classifyRegistrationError(new TypeError("Failed to fetch"), "safari")).toEqual({
            reason: "network",
        });
        expect(
            classifyRegistrationError({ name: "PushServiceError", message: "unavailable" }, "firefox"),
        ).toEqual({ reason: "push-service-unavailable" });
        expect(classifyRegistrationError(new ApiError(0, "network", "offline"), "chromium")).toEqual(
            { reason: "network" },
        );
        expect(
            classifyRegistrationError(new ApiError(503, "push_disabled", "off"), "chromium"),
        ).toEqual({ reason: "server-disabled" });
    });
});

describe("reconcilePushRegistration", () => {
    it("skips when the preference is unset or off", async () => {
        const server = new FakeServer().install();
        expect(
            await reconcilePushRegistration(ORG, { permission: "granted", hint: "chromium" }),
        ).toEqual({ ok: false, reason: "not-enabled" });
        window.localStorage.setItem(notificationPreferenceKey(ORG), "off");
        expect(
            await reconcilePushRegistration(ORG, { permission: "granted", hint: "chromium" }),
        ).toEqual({ ok: false, reason: "not-enabled" });
        expect(server.calls).toHaveLength(0);
    });

    it("skips when permission is not granted", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const server = new FakeServer().install();
        expect(
            await reconcilePushRegistration(ORG, { permission: "default", hint: "chromium" }),
        ).toEqual({ ok: false, reason: "not-enabled" });
        expect(
            await reconcilePushRegistration(ORG, { permission: "denied", hint: "chromium" }),
        ).toEqual({ ok: false, reason: "not-enabled" });
        expect(server.calls).toHaveLength(0);
    });

    it("registers when the preference is on and permission is granted", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server, false);
        server.install();

        const outcome = await reconcilePushRegistration(ORG, {
            permission: "granted",
            serviceWorker: container,
            hint: "chromium",
        });

        expect(outcome).toEqual({ ok: false, reason: "server-disabled" });
        expect(server.callsFor("GET", "/push/key")).toHaveLength(1);
    });
});

describe("removePushRegistration", () => {
    it("removes the actor row by endpoint without unsubscribing the browser", async () => {
        const existing = browserSubscription();
        const { registration, subscribe } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            ["install"]();

        const outcome = await removePushRegistration(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: true, removed: true });
        expect(existing.unsubscribe).not.toHaveBeenCalled();
        expect(subscribe).not.toHaveBeenCalled();
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.body).toEqual({ endpoint: ENDPOINT });
        expect(call?.url).not.toContain(ENDPOINT);
    });

    it("succeeds without a request when no browser subscription exists", async () => {
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container } = fakeContainer(registration);
        const server = new FakeServer().install();

        const outcome = await removePushRegistration(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: true, removed: false });
        expect(server.calls).toHaveLength(0);
    });

    it("classifies a remove failure", async () => {
        const existing = browserSubscription();
        const { registration } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        new FakeServer()
            .respond(
                "POST",
                "/push/subscriptions/remove",
                apiError(500, "internal", "boom"),
            )
            ["install"]();

        const outcome = await removePushRegistration(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "network" });
        expect(existing.unsubscribe).not.toHaveBeenCalled();
    });

    it("reports an error instead of absence when the service worker read rejects", async () => {
        const container = {
            getRegistration: vi.fn(async () => {
                throw new Error("read failed");
            }),
        } as unknown as ServiceWorkerContainer;
        const server = new FakeServer().install();

        const outcome = await removePushRegistration(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "push-service-unavailable" });
        expect(server.calls).toHaveLength(0);
    });

    it("reports an error instead of absence when the subscription read rejects", async () => {
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => {
                    throw new Error("read failed");
                }),
            },
        } as unknown as ServiceWorkerRegistration;
        const { container } = fakeContainer(registration);
        const server = new FakeServer().install();

        const outcome = await removePushRegistration(ORG, { serviceWorker: container });

        expect(outcome).toEqual({ ok: false, reason: "push-service-unavailable" });
        expect(server.calls).toHaveLength(0);
    });
});

describe("removePushSubscriptionForSignOut", () => {
    it("removes the endpoint with the current token and resolves true", async () => {
        const existing = browserSubscription();
        const { registration } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            ["install"]();

        await expect(
            removePushSubscriptionForSignOut(ORG, { serviceWorker: container, token: "outgoing-token" }),
        ).resolves.toBe(true);
        expect(existing.unsubscribe).not.toHaveBeenCalled();
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.body).toEqual({ endpoint: ENDPOINT });
        expect(call?.headers["authorization"]).toBe("Bearer outgoing-token");
    });

    it("resolves false when there is no subscription or the budget runs out", async () => {
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container } = fakeContainer(registration);
        new FakeServer().install();
        await expect(
            removePushSubscriptionForSignOut(ORG, {
                serviceWorker: container,
                token: "no-subscription-token",
            }),
        ).resolves.toBe(false);

        const hanging = {
            getRegistration: vi.fn(() => new Promise<ServiceWorkerRegistration | undefined>(() => undefined)),
        } as unknown as ServiceWorkerContainer;
        await expect(
            removePushSubscriptionForSignOut(ORG, {
                serviceWorker: hanging,
                budgetMs: 20,
                token: "budget-token",
            }),
        ).resolves.toBe(false);
    });

    it("binds the removal to the token active when the cleanup starts", async () => {
        setToken("original-token");
        try {
            const existing = browserSubscription();
            const { registration } = fakeRegistration(existing, existing);
            let releaseRead: () => void = () => undefined;
            const readGate = new Promise<ServiceWorkerRegistration>((resolve) => {
                releaseRead = () => resolve(registration);
            });
            const container = {
                getRegistration: vi.fn(async () => await readGate),
            } as unknown as ServiceWorkerContainer;
            const server = new FakeServer()
                .respond("POST", "/push/subscriptions/remove", { status: 204 })
                ["install"]();
            const cleanup = removePushSubscriptionForSignOut(ORG, { serviceWorker: container });
            setToken("replacement-token");
            releaseRead();
            await expect(cleanup).resolves.toBe(true);
            const [call] = server.callsFor("POST", "/push/subscriptions/remove");
            expect(call?.headers["authorization"]).toBe("Bearer original-token");
        } finally {
            setToken(null);
        }
    });

    it("posts the removal immediately when the endpoint is known synchronously", async () => {
        const fetchSpy = vi.fn(async () => ({ ok: true }) as Response);
        vi.stubGlobal("fetch", fetchSpy);
        const pending = removePushSubscriptionForSignOut(ORG, {
            token: "sync-token",
            endpoint: ENDPOINT,
        });
        expect(fetchSpy).toHaveBeenCalledTimes(1);
        const [url, init] = fetchSpy.mock.calls[0] as unknown as [string, RequestInit];
        expect(url).toBe(`/admin/v1/orgs/${ORG}/push/subscriptions/remove`);
        expect(new Headers(init.headers).get("authorization")).toBe("Bearer sync-token");
        expect(JSON.parse(String(init.body))).toEqual({ endpoint: ENDPOINT });
        await expect(pending).resolves.toBe(true);
    });

    it("does not wait behind an in-flight reconcile write", async () => {
        const created = browserSubscription();
        const { registration } = fakeRegistration(null, created);
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-1" });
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
        server.respond("POST", "/push/subscriptions/remove", { status: 204 });
        server.install();
        const innerFetch = globalThis.fetch;
        let releaseUpsert: () => void = () => undefined;
        let markUpsertStarted: () => void = () => undefined;
        const upsertStarted = new Promise<void>((resolve) => {
            markUpsertStarted = resolve;
        });
        const upsertGate = new Promise<void>((resolve) => {
            releaseUpsert = resolve;
        });
        const order: string[] = [];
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
                if (method === "POST" && url.endsWith("/push/subscriptions")) {
                    order.push("upsert");
                    markUpsertStarted();
                    await upsertGate;
                }
                if (method === "POST" && url.endsWith("/push/subscriptions/remove")) {
                    order.push("remove");
                }
                return innerFetch(input, init);
            }),
        );

        const reconcilePromise = registerForPush(ORG, {
            serviceWorker: container,
            hint: "chromium",
        });
        await upsertStarted;
        const removal = removePushSubscriptionForSignOut(ORG, {
            serviceWorker: container,
            token: "outgoing-token",
            budgetMs: 500,
        });
        await expect(removal).resolves.toBe(true);
        expect(order).toEqual(["upsert", "remove"]);
        releaseUpsert();
        await expect(reconcilePromise).resolves.toMatchObject({ ok: true });
    });

    it("returns false when the sign-out removal is rejected by the server", async () => {
        new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 500 })
            .install();
        await expect(
            removePushSubscriptionForSignOut(ORG, {
                token: "token",
                endpoint: ENDPOINT,
            }),
        ).resolves.toBe(false);
    });

    it("caps a hanging endpoint resolution within the budget", async () => {
        const hanging = {
            getRegistration: vi.fn(
                () => new Promise<ServiceWorkerRegistration | undefined>(() => undefined),
            ),
        } as unknown as ServiceWorkerContainer;
        const started = Date.now();
        await expect(
            removePushSubscriptionForSignOut(ORG, {
                serviceWorker: hanging,
                token: "token",
                budgetMs: 30,
            }),
        ).resolves.toBe(false);
        expect(Date.now() - started).toBeLessThan(1000);
    });

    it("resolves false for a missing organization or a missing token", async () => {
        const existing = browserSubscription();
        const { registration } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);
        new FakeServer().install();
        await expect(removePushSubscriptionForSignOut(null)).resolves.toBe(false);
        await expect(removePushSubscriptionForSignOut("")).resolves.toBe(false);
        await expect(
            removePushSubscriptionForSignOut(ORG, { serviceWorker: container, token: null }),
        ).resolves.toBe(false);
    });
});

describe("service worker helpers", () => {
    it("waits for serviceWorker.ready without registering a worker", async () => {
        const { registration } = fakeRegistration(null, browserSubscription());
        const { container, register } = fakeContainer(registration);

        await expect(waitForServiceWorkerRegistration(container, 50)).resolves.toBe(registration);
        expect(register).not.toHaveBeenCalled();
    });

    it("returns null when ready rejects or times out", async () => {
        const rejected = {
            ready: Promise.reject(new Error("no worker")),
            register: vi.fn(),
        } as unknown as ServiceWorkerContainer;
        await expect(waitForServiceWorkerRegistration(rejected, 50)).resolves.toBeNull();

        const hanging = {
            ready: new Promise<ServiceWorkerRegistration>(() => undefined),
            register: vi.fn(),
        } as unknown as ServiceWorkerContainer;
        await expect(waitForServiceWorkerRegistration(hanging, 10)).resolves.toBeNull();
    });

    it("reads the existing registration and current endpoint", async () => {
        const existing = browserSubscription();
        const { registration } = fakeRegistration(existing, existing);
        const { container } = fakeContainer(registration);

        await expect(readServiceWorkerRegistration(container)).resolves.toEqual({
            status: "found",
            registration,
        });
        await expect(readCurrentPushEndpoint(container)).resolves.toEqual({
            status: "found",
            endpoint: ENDPOINT,
            subscription: existing,
        });
        await expect(readServiceWorkerRegistration(undefined)).resolves.toEqual({
            status: "absent",
        });
        await expect(readCurrentPushEndpoint(undefined)).resolves.toEqual({
            status: "absent",
        });
    });

    it("distinguishes read errors from absence", async () => {
        const failingRegistration = {
            getRegistration: vi.fn(async () => {
                throw new Error("registration lookup failed");
            }),
        } as unknown as ServiceWorkerContainer;
        await expect(readServiceWorkerRegistration(failingRegistration)).resolves.toMatchObject({
            status: "error",
        });

        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => {
                    throw new Error("subscription lookup failed");
                }),
            },
        } as unknown as ServiceWorkerRegistration;
        const container = fakeContainer(registration).container;
        await expect(readCurrentPushEndpoint(container)).resolves.toMatchObject({
            status: "error",
        });
    });
});

describe("stale write cancellation and serialization", () => {
    it("cancels a reconcile when the preference turns off before the service worker is ready", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const created = browserSubscription();
        const { registration, subscribe, getSubscription } = fakeRegistration(null, created);
        let releaseReady: () => void = () => undefined;
        const ready = new Promise<ServiceWorkerRegistration>((resolve) => {
            releaseReady = () => resolve(registration);
        });
        const container = {
            ready,
            getRegistration: vi.fn(async () => registration),
            register: vi.fn(),
        } as unknown as ServiceWorkerContainer;
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-1" });
        upsertRoute(server);
        server.install();

        const pending = reconcilePushRegistration(ORG, {
            permission: "granted",
            serviceWorker: container,
            hint: "chromium",
        });
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(server.callsFor("GET", "/push/key")).toHaveLength(1);
        window.localStorage.setItem(notificationPreferenceKey(ORG), "off");
        releaseReady();

        await expect(pending).resolves.toEqual({ ok: false, reason: "cancelled" });
        expect(subscribe).not.toHaveBeenCalled();
        expect(getSubscription).not.toHaveBeenCalled();
        expect(server.calls.map((call) => `${call.method} ${call.url}`)).toEqual([
            `GET /admin/v1/orgs/${ORG}/push/key`,
        ]);
    });

    it("serializes removal behind an in-flight upsert and suppresses the stale lookup", async () => {
        window.localStorage.setItem(notificationPreferenceKey(ORG), "on");
        const created = browserSubscription();
        const { registration } = fakeRegistration(null, created);
        const { container } = fakeContainer(registration);
        const server = new FakeServer();
        keyRoute(server);
        lookupRoute(server, { registered: true, id: "sub-1" });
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
        server.respond("POST", "/push/subscriptions/remove", { status: 204 });
        server.install();
        const innerFetch = globalThis.fetch;
        let releaseUpsert: () => void = () => undefined;
        let markUpsertStarted: () => void = () => undefined;
        const upsertStarted = new Promise<void>((resolve) => {
            markUpsertStarted = resolve;
        });
        const upsertGate = new Promise<void>((resolve) => {
            releaseUpsert = resolve;
        });
        const order: string[] = [];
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
                order.push(`${method} ${url.split("/").pop()}`);
                if (method === "POST" && url.endsWith(`/admin/v1/orgs/${ORG}/push/subscriptions`)) {
                    markUpsertStarted();
                    await upsertGate;
                }
                return innerFetch(input, init);
            }),
        );

        const reconcilePromise = reconcilePushRegistration(ORG, {
            permission: "granted",
            serviceWorker: container,
            hint: "chromium",
        });
        await upsertStarted;
        window.localStorage.setItem(notificationPreferenceKey(ORG), "off");
        const removePromise = removePushRegistration(ORG, {
            serviceWorker: container,
            hint: "chromium",
        });
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(order.filter((entry) => entry.endsWith(" remove"))).toHaveLength(0);
        releaseUpsert();

        await expect(reconcilePromise).resolves.toEqual({ ok: false, reason: "cancelled" });
        await expect(removePromise).resolves.toEqual({ ok: true, removed: true });
        expect(order).toEqual(["GET key", "POST subscriptions", "POST remove"]);
    });
});
