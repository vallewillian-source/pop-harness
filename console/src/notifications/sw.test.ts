import { beforeAll, describe, expect, it, vi } from "vitest";
import { pwa as enUSPwa } from "../i18n/en-US/pwa";
import { pwa as ptBRPwa } from "../i18n/pt-BR/pwa";

const ORIGIN = "https://console.example.test";
const CACHE_NAME = "poph-console-notifications-v1";
const TEMPLATE_KEY = "/notification-templates";

let swSource = "";
let vmCreateContext: ((context: Record<string, unknown>) => object) | null = null;
let vmRunInContext: ((code: string, context: object, options?: Record<string, unknown>) => unknown) | null =
    null;

beforeAll(async () => {
    const fsModule = "node:fs";
    const vmModule = "node:vm";
    const fs = (await import(fsModule)) as {
        readFileSync: (path: string, encoding: string) => string;
    };
    const vm = (await import(vmModule)) as {
        createContext: (context: Record<string, unknown>) => object;
        runInContext: (code: string, context: object, options?: Record<string, unknown>) => unknown;
    };
    swSource = fs.readFileSync("public/sw.js", "utf8");
    vmCreateContext = vm.createContext;
    vmRunInContext = vm.runInContext;
});

function templateStrings(source: typeof ptBRPwa | typeof enUSPwa) {
    return {
        pushTitleMessage: source.pushTitleMessage,
        pushBodyMessage: source.pushBodyMessage,
        pushTitleAssigned: source.pushTitleAssigned,
        pushBodyAssigned: source.pushBodyAssigned,
    };
}

class FakeResponse {
    private readonly body: string;

    constructor(body: string) {
        this.body = body;
    }

    async text(): Promise<string> {
        return this.body;
    }

    async json(): Promise<unknown> {
        return JSON.parse(this.body);
    }
}

type FakeClient = {
    url: string;
    type: string;
    focused: boolean;
    visibilityState: string;
    focus: ReturnType<typeof vi.fn>;
    postMessage: ReturnType<typeof vi.fn>;
};

type FakeNotification = {
    tag?: string;
    data?: { url?: string; marker?: string };
    close: ReturnType<typeof vi.fn>;
};

type Harness = {
    windows: FakeClient[];
    notifications: FakeNotification[];
    showNotification: ReturnType<typeof vi.fn>;
    getNotifications: ReturnType<typeof vi.fn>;
    subscribe: ReturnType<typeof vi.fn>;
    openWindow: ReturnType<typeof vi.fn>;
    claim: ReturnType<typeof vi.fn>;
    skipWaiting: ReturnType<typeof vi.fn>;
    cacheStores: Map<string, Map<string, string>>;
    dispatch: (type: string, event?: Record<string, unknown>) => Promise<unknown[]>;
    client: (overrides?: Partial<FakeClient>) => FakeClient;
};

function createHarness(): Harness {
    const listeners = new Map<string, Array<(event: Record<string, unknown>) => void>>();
    const windows: FakeClient[] = [];
    const notifications: FakeNotification[] = [];
    const cacheStores = new Map<string, Map<string, string>>();
    const openWindow = vi.fn(async (url: string) => ({ url }));
    const claim = vi.fn(async () => undefined);
    const skipWaiting = vi.fn();
    const showNotification = vi.fn(
        async (_title: string, options: Record<string, unknown> = {}) => {
            const close = vi.fn();
            notifications.push({
                tag: typeof options.tag === "string" ? options.tag : undefined,
                data: options.data as FakeNotification["data"],
                close,
            });
        },
    );
    const getNotifications = vi.fn(async (filter?: { tag?: string }) => {
        if (!filter || typeof filter.tag !== "string") return notifications;
        return notifications.filter((item) => item.tag === filter.tag);
    });
    const subscribe = vi.fn(async () => ({ endpoint: "https://push.example.test/subscription" }));
    const clients = {
        matchAll: vi.fn(async () => windows),
        openWindow,
        claim,
    };
    const registration = {
        showNotification,
        getNotifications,
        pushManager: { subscribe },
    };
    const caches = {
        open: vi.fn(async (name: string) => {
            let store = cacheStores.get(name);
            if (!store) {
                store = new Map<string, string>();
                cacheStores.set(name, store);
            }
            const target = store;
            return {
                put: vi.fn(async (key: string, response: FakeResponse) => {
                    target.set(String(key), await response.text());
                }),
                match: vi.fn(async (key: string) => {
                    const text = target.get(String(key));
                    if (text === undefined) return undefined;
                    return {
                        ok: true,
                        json: async () => JSON.parse(text),
                        text: async () => text,
                    };
                }),
            };
        }),
    };
    const self = {
        location: { origin: ORIGIN },
        addEventListener: vi.fn(
            (type: string, listener: (event: Record<string, unknown>) => void) => {
                const list = listeners.get(type) ?? [];
                list.push(listener);
                listeners.set(type, list);
            },
        ),
        skipWaiting,
        clients,
        registration,
        caches,
    };
    if (!vmCreateContext || !vmRunInContext) throw new Error("VM not ready");
    const context = vmCreateContext({ self, URL, Response: FakeResponse, console });
    vmRunInContext(swSource, context, { filename: "sw.js" });

    const dispatch = async (type: string, event: Record<string, unknown> = {}) => {
        const pending: Array<Promise<unknown>> = [];
        const full: Record<string, unknown> = {
            ...event,
            waitUntil: (promise: Promise<unknown>) => {
                pending.push(Promise.resolve(promise));
            },
        };
        for (const listener of listeners.get(type) ?? []) listener(full);
        return Promise.all(pending);
    };

    const client = (overrides: Partial<FakeClient> = {}): FakeClient => ({
        url: `${ORIGIN}/orgs/org-1/inbox/other`,
        type: "window",
        focused: false,
        visibilityState: "visible",
        focus: vi.fn(async () => undefined),
        postMessage: vi.fn(),
        ...overrides,
    });

    return {
        windows,
        notifications,
        showNotification,
        getNotifications,
        subscribe,
        openWindow,
        claim,
        skipWaiting,
        cacheStores,
        dispatch,
        client,
    };
}

function pushEvent(payload: Record<string, unknown>, invalidJson = false) {
    return {
        data: {
            json: () => {
                if (invalidJson) throw new Error("invalid payload");
                return payload;
            },
        },
    };
}

function messageEvent(data: unknown, source: Record<string, unknown>, origin = ORIGIN) {
    return { data, source, origin };
}

function messagePayload(
    locale: string,
    strings: ReturnType<typeof templateStrings>,
    overrides: Record<string, unknown> = {},
) {
    return {
        type: "notification-templates",
        version: 1,
        locale,
        strings,
        ...overrides,
    };
}

function storedTemplates(harness: Harness): unknown {
    const raw = harness.cacheStores.get(CACHE_NAME)?.get(TEMPLATE_KEY);
    return raw === undefined ? undefined : JSON.parse(raw);
}

describe("service worker lifecycle", () => {
    it("claims clients on activate and skips waiting on install", async () => {
        const harness = createHarness();
        await harness.dispatch("install");
        await harness.dispatch("activate");
        expect(harness.skipWaiting).toHaveBeenCalledOnce();
        expect(harness.claim).toHaveBeenCalledOnce();
    });
});

describe("service worker templates", () => {
    it("stores pt-BR and en-US templates and substitutes placeholders", async () => {
        const harness = createHarness();
        const source = harness.client({ url: `${ORIGIN}/orgs/org-1/inbox/conv-1` });
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("pt-BR", templateStrings(ptBRPwa)), source),
        );
        expect(storedTemplates(harness)).toEqual({
            version: 1,
            locale: "pt-BR",
            strings: templateStrings(ptBRPwa),
        });

        const payload = {
            version: 1,
            kind: "message.created",
            title: "New message",
            body: "Fallback",
            conversation_id: "conv-1",
            department: "Support",
            channel: "whatsapp",
            url: "/orgs/org-1/inbox/conv-1",
        };
        await harness.dispatch("push", pushEvent(payload));
        const expectedPtTitle = ptBRPwa.pushTitleMessage
            .replace("{department}", "Support")
            .replace("{channel}", "whatsapp");
        const expectedPtBody = ptBRPwa.pushBodyMessage
            .replace("{department}", "Support")
            .replace("{channel}", "whatsapp");
        expect(harness.showNotification).toHaveBeenLastCalledWith(
            expectedPtTitle,
            expect.objectContaining({
                body: expectedPtBody,
                icon: "/icons/icon-192.png",
                tag: "conversation:conv-1",
                renotify: true,
                data: expect.objectContaining({
                    url: `${ORIGIN}/orgs/org-1/inbox/conv-1`,
                    marker: expect.any(String),
                }),
            }),
        );

        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa)), source),
        );
        expect(storedTemplates(harness)).toEqual({
            version: 1,
            locale: "en-US",
            strings: templateStrings(enUSPwa),
        });
        await harness.dispatch("push", pushEvent(payload));
        const expectedEnTitle = enUSPwa.pushTitleMessage
            .replace("{department}", "Support")
            .replace("{channel}", "whatsapp");
        const expectedEnBody = enUSPwa.pushBodyMessage
            .replace("{department}", "Support")
            .replace("{channel}", "whatsapp");
        expect(harness.showNotification).toHaveBeenLastCalledWith(
            expectedEnTitle,
            expect.objectContaining({ body: expectedEnBody }),
        );
        expect(expectedPtTitle).not.toBe(expectedEnTitle);
        expect(expectedPtBody).not.toBe(expectedEnBody);
    });

    it("uses assignment templates for assignment pushes", async () => {
        const harness = createHarness();
        const source = harness.client();
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa)), source),
        );
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "assignment.changed",
                title: "New assignment",
                body: "Fallback",
                conversation_id: "conv-2",
                department: "Billing",
                channel: "internal",
                url: "/orgs/org-1/inbox/conv-2",
            }),
        );
        const expectedTitle = enUSPwa.pushTitleAssigned
            .replace("{department}", "Billing")
            .replace("{channel}", "internal");
        const expectedBody = enUSPwa.pushBodyAssigned
            .replace("{department}", "Billing")
            .replace("{channel}", "internal");
        expect(harness.showNotification).toHaveBeenCalledWith(
            expectedTitle,
            expect.objectContaining({
                body: expectedBody,
                tag: "conversation:conv-2",
                renotify: true,
            }),
        );
    });

    it("falls back to payload title and body when templates are missing", async () => {
        const harness = createHarness();
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support · WhatsApp",
                department: "Support",
                channel: "whatsapp",
                conversation_id: "conv-3",
                url: "/orgs/org-1/inbox/conv-3",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledWith(
            "New message",
            expect.objectContaining({
                body: "Support · WhatsApp",
                tag: "conversation:conv-3",
                renotify: true,
            }),
        );
    });

    it("falls back to payload title and body when cached templates are invalid", async () => {
        const harness = createHarness();
        harness.cacheStores.set(CACHE_NAME, new Map([[TEMPLATE_KEY, '{"version":2}']]));
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "Fallback title",
                body: "Fallback body",
                url: "/orgs/org-1/inbox/conv-4",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledWith(
            "Fallback title",
            expect.objectContaining({ body: "Fallback body" }),
        );
    });

    it("rejects templates from foreign origins, foreign sources and invalid shapes", async () => {
        const harness = createHarness();
        const foreignOriginClient = harness.client({ url: "https://evil.example/console" });
        await harness.dispatch(
            "message",
            messageEvent(
                messagePayload("en-US", templateStrings(enUSPwa)),
                harness.client(),
                "https://evil.example",
            ),
        );
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa)), foreignOriginClient),
        );
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa)), {
                url: `${ORIGIN}/orgs/org-1/inbox/conv-1`,
                type: "service-worker",
            }),
        );
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa)), {
                url: `${ORIGIN}/orgs/org-1/inbox/conv-1`,
            }),
        );
        await harness.dispatch(
            "message",
            messageEvent({ type: "other-message", version: 1 }, harness.client()),
        );
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa), { version: 2 }), harness.client()),
        );
        const oversized = {
            ...templateStrings(enUSPwa),
            pushTitleMessage: "x".repeat(201),
        };
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", oversized), harness.client()),
        );
        const unknownKey = {
            ...templateStrings(enUSPwa),
            extraTemplate: "value",
        };
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", unknownKey), harness.client()),
        );
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", templateStrings(enUSPwa), { locale: "not a locale!" }), harness.client()),
        );
        expect(storedTemplates(harness)).toBeUndefined();
    });

    it("accepts template values at the 200 character limit", async () => {
        const harness = createHarness();
        const boundary = {
            ...templateStrings(enUSPwa),
            pushTitleMessage: "x".repeat(200),
        };
        await harness.dispatch(
            "message",
            messageEvent(messagePayload("en-US", boundary), harness.client()),
        );
        expect(storedTemplates(harness)).toEqual({
            version: 1,
            locale: "en-US",
            strings: boundary,
        });
    });
});

describe("service worker focus suppression", () => {
    it("shows then closes a notification when a focused visible same-origin window exists", async () => {
        const harness = createHarness();
        harness.windows.push(harness.client({ focused: true, visibilityState: "visible" }));
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support",
                conversation_id: "conv-5",
                url: "/orgs/org-1/inbox/conv-5",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledOnce();
        expect(harness.notifications[0]?.close).toHaveBeenCalledOnce();
    });

    it("keeps the notification when the same-origin window is hidden or unfocused", async () => {
        const hidden = createHarness();
        hidden.windows.push(hidden.client({ focused: true, visibilityState: "hidden" }));
        await hidden.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support",
                conversation_id: "conv-6",
                url: "/orgs/org-1/inbox/conv-6",
            }),
        );
        expect(hidden.showNotification).toHaveBeenCalledOnce();
        expect(hidden.notifications[0]?.close).not.toHaveBeenCalled();

        const unfocused = createHarness();
        unfocused.windows.push(unfocused.client({ focused: false, visibilityState: "visible" }));
        await unfocused.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support",
                conversation_id: "conv-6",
                url: "/orgs/org-1/inbox/conv-6",
            }),
        );
        expect(unfocused.showNotification).toHaveBeenCalledOnce();
        expect(unfocused.notifications[0]?.close).not.toHaveBeenCalled();
    });

    it("ignores focused visible windows from another origin", async () => {
        const harness = createHarness();
        harness.windows.push(
            harness.client({
                url: "https://evil.example/console",
                focused: true,
                visibilityState: "visible",
            }),
        );
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support",
                conversation_id: "conv-7",
                url: "/orgs/org-1/inbox/conv-7",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledOnce();
        expect(harness.notifications[0]?.close).not.toHaveBeenCalled();
    });

    it("always shows test notifications even with a focused visible window", async () => {
        const harness = createHarness();
        harness.windows.push(harness.client({ focused: true, visibilityState: "visible" }));
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "test",
                title: "Test notification",
                body: "This is a test",
                conversation_id: "conv-8",
                url: "/orgs/org-1/inbox/conv-8",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledWith(
            "Test notification",
            expect.objectContaining({ body: "This is a test" }),
        );
        expect(harness.notifications[0]?.close).not.toHaveBeenCalled();
    });

    it("keeps an untagged test notification when a later invalid push is suppressed", async () => {
        const harness = createHarness();
        harness.windows.push(harness.client({ focused: true, visibilityState: "visible" }));
        await harness.dispatch(
            "push",
            pushEvent({ kind: "test", title: "Test notification", body: "This is a test", url: "/" }),
        );
        const testNotification = harness.notifications[0];
        expect(testNotification?.tag).toBeUndefined();
        expect(testNotification?.data?.url).toBe(`${ORIGIN}/`);
        expect(testNotification?.close).not.toHaveBeenCalled();

        await harness.dispatch("push", pushEvent({}, true));
        expect(harness.showNotification).toHaveBeenCalledTimes(2);
        expect(harness.showNotification).toHaveBeenLastCalledWith(
            "POP Console",
            expect.objectContaining({ body: "" }),
        );
        const suppressedNotification = harness.notifications[1];
        expect(suppressedNotification?.tag).toBeUndefined();
        expect(suppressedNotification?.data?.url).toBe(`${ORIGIN}/`);
        expect(testNotification?.close).not.toHaveBeenCalled();
        expect(suppressedNotification?.close).toHaveBeenCalledOnce();
    });

    it("closes only the notification that was just shown when another shares its tag", async () => {
        const harness = createHarness();
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "First",
                body: "First body",
                conversation_id: "conv-shared",
                url: "/orgs/org-1/inbox/conv-shared",
            }),
        );
        const first = harness.notifications[0];
        expect(first?.close).not.toHaveBeenCalled();

        harness.windows.push(harness.client({ focused: true, visibilityState: "visible" }));
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "Second",
                body: "Second body",
                conversation_id: "conv-shared",
                url: "/orgs/org-1/inbox/conv-shared",
            }),
        );
        expect(first?.close).not.toHaveBeenCalled();
        expect(harness.notifications[1]?.close).toHaveBeenCalledOnce();
    });
});

describe("service worker click routing", () => {
    it("focuses an existing same-origin window and posts the notification click", async () => {
        const harness = createHarness();
        const existing = harness.client({ url: `${ORIGIN}/orgs/org-1/inbox/other` });
        harness.windows.push(existing);
        const close = vi.fn();
        await harness.dispatch("notificationclick", {
            notification: {
                close,
                data: { url: "/orgs/org-1/inbox/conv-9" },
            },
        });
        expect(close).toHaveBeenCalledOnce();
        expect(existing.focus).toHaveBeenCalledOnce();
        expect(existing.postMessage).toHaveBeenCalledWith({
            type: "notification-click",
            url: `${ORIGIN}/orgs/org-1/inbox/conv-9`,
        });
        const focusOrder = existing.focus.mock.invocationCallOrder.at(0) ?? -1;
        const postOrder = existing.postMessage.mock.invocationCallOrder.at(0) ?? -1;
        expect(focusOrder).toBeGreaterThanOrEqual(0);
        expect(focusOrder).toBeLessThan(postOrder);
        expect(harness.openWindow).not.toHaveBeenCalled();
    });

    it("opens a window when no same-origin window exists", async () => {
        const harness = createHarness();
        const close = vi.fn();
        await harness.dispatch("notificationclick", {
            notification: {
                close,
                data: { url: "/orgs/org-1/inbox/conv-10" },
            },
        });
        expect(close).toHaveBeenCalledOnce();
        expect(harness.openWindow).toHaveBeenCalledWith(`${ORIGIN}/orgs/org-1/inbox/conv-10`);
    });

    it("rejects cross-origin target urls and opens the origin root", async () => {
        const harness = createHarness();
        await harness.dispatch("notificationclick", {
            notification: {
                close: vi.fn(),
                data: { url: "https://evil.example/steal" },
            },
        });
        expect(harness.openWindow).toHaveBeenCalledWith(`${ORIGIN}/`);
        expect(harness.openWindow).not.toHaveBeenCalledWith("https://evil.example/steal");
    });

    it("accepts only root-relative paths and explicit same-origin http urls", async () => {
        const cases: Array<{ url: unknown; expected: string }> = [
            { url: "/inbox/42", expected: `${ORIGIN}/inbox/42` },
            { url: `${ORIGIN}/inbox/42`, expected: `${ORIGIN}/inbox/42` },
            { url: `${ORIGIN}/inbox/42?tab=chat#item`, expected: `${ORIGIN}/inbox/42?tab=chat#item` },
            { url: "inbox/42", expected: `${ORIGIN}/` },
            { url: "//evil.example/steal", expected: `${ORIGIN}/` },
            { url: "https://evil.example/steal", expected: `${ORIGIN}/` },
            { url: "javascript:alert(1)", expected: `${ORIGIN}/` },
            { url: "data:text/html,hello", expected: `${ORIGIN}/` },
            { url: " /inbox/42", expected: `${ORIGIN}/` },
            { url: 42, expected: `${ORIGIN}/` },
        ];
        for (const item of cases) {
            const harness = createHarness();
            await harness.dispatch("notificationclick", {
                notification: { close: vi.fn(), data: { url: item.url } },
            });
            expect(harness.openWindow).toHaveBeenCalledWith(item.expected);
        }
    });

    it("routes a bare relative click target to the origin root in an existing window", async () => {
        const harness = createHarness();
        const existing = harness.client({ url: `${ORIGIN}/orgs/org-1/inbox/other` });
        harness.windows.push(existing);
        await harness.dispatch("notificationclick", {
            notification: {
                close: vi.fn(),
                data: { url: "inbox/42" },
            },
        });
        expect(existing.postMessage).toHaveBeenCalledWith({
            type: "notification-click",
            url: `${ORIGIN}/`,
        });
        expect(harness.openWindow).not.toHaveBeenCalled();
    });

    it("falls back to the origin root for invalid push urls", async () => {
        const harness = createHarness();
        await harness.dispatch(
            "push",
            pushEvent({
                kind: "message.created",
                title: "New message",
                body: "Support",
                conversation_id: "conv-bad-url",
                url: "inbox/42",
            }),
        );
        expect(harness.showNotification).toHaveBeenCalledWith(
            "New message",
            expect.objectContaining({
                data: expect.objectContaining({ url: `${ORIGIN}/` }),
            }),
        );
    });

    it("ignores cross-origin windows when choosing where to route the click", async () => {
        const harness = createHarness();
        harness.windows.push(harness.client({ url: "https://evil.example/console" }));
        await harness.dispatch("notificationclick", {
            notification: {
                close: vi.fn(),
                data: { url: "/orgs/org-1/inbox/conv-11" },
            },
        });
        expect(harness.openWindow).toHaveBeenCalledWith(`${ORIGIN}/orgs/org-1/inbox/conv-11`);
        expect(harness.windows[0]?.focus).not.toHaveBeenCalled();
        expect(harness.windows[0]?.postMessage).not.toHaveBeenCalled();
    });
});

describe("service worker subscription change", () => {
    it("resubscribes with the old applicationServerKey and notifies window clients", async () => {
        const harness = createHarness();
        const window = harness.client();
        const foreign = harness.client({
            url: "https://evil.example/console",
            focused: true,
            visibilityState: "visible",
        });
        harness.windows.push(window, foreign);
        const oldKey = new Uint8Array([4, 5, 6]);
        await harness.dispatch("pushsubscriptionchange", {
            oldSubscription: { options: { applicationServerKey: oldKey } },
        });
        expect(harness.subscribe).toHaveBeenCalledWith({
            userVisibleOnly: true,
            applicationServerKey: oldKey,
        });
        expect(window.postMessage).toHaveBeenCalledWith({ type: "subscription-changed" });
        expect(foreign.postMessage).not.toHaveBeenCalled();
    });

    it("resubscribes without a key when the old subscription has none", async () => {
        const harness = createHarness();
        const window = harness.client();
        harness.windows.push(window);
        await harness.dispatch("pushsubscriptionchange", { oldSubscription: null });
        expect(harness.subscribe).toHaveBeenCalledWith({ userVisibleOnly: true });
        expect(window.postMessage).toHaveBeenCalledWith({ type: "subscription-changed" });
    });

    it("still notifies window clients when resubscribe fails", async () => {
        const harness = createHarness();
        harness.subscribe.mockRejectedValueOnce(new Error("push service unavailable"));
        const window = harness.client();
        harness.windows.push(window);
        await harness.dispatch("pushsubscriptionchange", {
            oldSubscription: { options: { applicationServerKey: new Uint8Array([1]) } },
        });
        expect(window.postMessage).toHaveBeenCalledWith({ type: "subscription-changed" });
    });
});
