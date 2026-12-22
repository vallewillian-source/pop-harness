import { createElement, type ReactNode } from "react";
import { act, renderHook, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrgEvent } from "../api/events";
import type { NotificationDecision, NotificationPayload } from "../api/notifications";
import { base64UrlToBytes } from "../api/push";
import type { ConsoleHostBridge, ConsoleHostNotification } from "./capability";
import { forceLocale, setLocale } from "../i18n";
import { pwa as enUSPwa } from "../i18n/en-US/pwa";
import { pwa as ptBRPwa } from "../i18n/pt-BR/pwa";
import { ALERT_STALE_MS, writeInboxSoundEnabled } from "../hooks/useInboxAlerts";
import { FakeServer } from "../testing/server";
import {
    localizedChannelLabel,
    notificationContent,
    useConsoleNotifications,
    type ConsoleNotificationDecisionSource,
    type UseConsoleNotificationsOptions,
} from "./useConsoleNotifications";
import {
    notificationPreferenceKey,
    writeNotificationPreference,
} from "./preferences";
import type {
    NotificationTemplateStrings,
    ServiceWorkerMessageSource,
} from "./serviceWorkerChannel";

const ORG = "org_1";
const ORG_B = "org_2";
const ACTOR = "usr_ana";
const ACTOR_ID = "user:usr_ana";
const VAPID_PUBLIC =
    "BMo1HqKF6skMZYykrte9duqYwBD08mDQKTunRkJdD3sTJ9E-yyN6sJlPWTpKNhp-y2KeS6oANHF-q3w37bClb7U";
const ENDPOINT = "https://push.example.test/subscription/1";
const CHROME_UA =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

type Deferred<T> = {
    promise: Promise<T>;
    resolve: (value: T) => void;
    reject: (reason?: unknown) => void;
};

function deferred<T>(): Deferred<T> {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

async function flush(times = 16): Promise<void> {
    for (let index = 0; index < times; index += 1) await Promise.resolve();
}

function messagePayload(overrides: Record<string, unknown> = {}): NotificationPayload {
    return {
        version: 1,
        kind: "message.created",
        title: "New message",
        body: "Support · WhatsApp",
        org_id: ORG,
        conversation_id: "conv_1",
        department: "Support",
        channel: "whatsapp",
        url: `/orgs/${ORG}/inbox/conv_1`,
        ...overrides,
    } as NotificationPayload;
}

function assignmentPayload(overrides: Record<string, unknown> = {}): NotificationPayload {
    return messagePayload({
        kind: "assignment.changed",
        title: "New assignment",
        ...overrides,
    });
}

function messageEvent(
    id: number,
    conversationId: string = "conv_1",
    overrides: Record<string, unknown> = {},
): OrgEvent {
    return {
        id,
        kind: "message.created",
        conversationId,
        data: {
            conversation_id: conversationId,
            message_id: `msg_${id}`,
            direction: "in",
            role: "user",
            origin: "customer",
            author_id: "user:customer",
            created_at: Date.now(),
            ...overrides,
        },
    };
}

function assignmentEvent(
    id: number,
    conversationId: string = "conv_1",
    overrides: Record<string, unknown> = {},
): OrgEvent {
    return {
        id,
        kind: "assignment.changed",
        conversationId,
        data: {
            conversation_id: conversationId,
            status: "transferred",
            assignee_id: ACTOR_ID,
            actor_id: "user:other",
            created_at: Date.now(),
            ...overrides,
        },
    };
}

function fill(template: string, values: Record<string, string>): string {
    return template
        .replace(/\{department\}/g, () => values["department"] ?? "")
        .replace(/\{channel\}/g, () => values["channel"] ?? "");
}

function templateStrings(source: typeof enUSPwa | typeof ptBRPwa): NotificationTemplateStrings {
    return {
        pushTitleMessage: source.pushTitleMessage,
        pushBodyMessage: source.pushBodyMessage,
        pushTitleAssigned: source.pushTitleAssigned,
        pushBodyAssigned: source.pushBodyAssigned,
    };
}

type ShownNotification = {
    title: string;
    options?: NotificationOptions;
    onclick: (() => void) | null;
    close: ReturnType<typeof vi.fn>;
};

function installNotificationConstructor(permission: NotificationPermission = "granted") {
    const shown: ShownNotification[] = [];
    class FakeNotification {
        static permission: NotificationPermission = permission;
        static requestPermission = vi.fn(async () => permission);
        onclick: (() => void) | null = null;
        close = vi.fn();
        constructor(
            public title: string,
            public options?: NotificationOptions,
        ) {
            shown.push(this);
        }
    }
    return { shown, Notifications: FakeNotification as unknown as typeof Notification };
}

function installPageOnly() {
    const notifications = installNotificationConstructor("granted");
    vi.stubGlobal("Notification", notifications.Notifications);
    vi.stubGlobal("PushManager", undefined);
    vi.stubGlobal("isSecureContext", true);
    vi.stubGlobal("consoleHost", undefined);
    return notifications;
}

function installAudio() {
    const starts: number[] = [];
    const stops: number[] = [];
    const oscillators: {
        start: ReturnType<typeof vi.fn>;
        stop: ReturnType<typeof vi.fn>;
        frequency: { value: number };
    }[] = [];
    const context = {
        currentTime: 0,
        destination: {},
        state: "running",
        createOscillator: () => {
            const oscillator = {
                type: "sine",
                frequency: { value: 0 },
                connect: vi.fn(),
                start: vi.fn((when: number) => {
                    starts.push(when);
                }),
                stop: vi.fn((when: number) => {
                    stops.push(when);
                }),
            };
            oscillators.push(oscillator);
            return oscillator;
        },
        createGain: () => ({
            gain: {
                setValueAtTime: vi.fn(),
                exponentialRampToValueAtTime: vi.fn(),
            },
            connect: vi.fn(),
        }),
        resume: vi.fn(async () => undefined),
        close: vi.fn(async () => undefined),
    };
    const Stub = vi.fn(function StubAudioContext() {
        return context;
    });
    vi.stubGlobal("AudioContext", Stub);
    return { starts, stops, oscillators, context, Stub };
}

function unlockAudio(): void {
    act(() => {
        window.dispatchEvent(new Event("pointerdown"));
    });
}

function setDocumentVisibility(hidden: boolean): void {
    Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
    Object.defineProperty(document, "visibilityState", {
        configurable: true,
        get: () => (hidden ? "hidden" : "visible"),
    });
}

function setDocumentFocus(focused: boolean): void {
    Object.defineProperty(document, "hasFocus", { configurable: true, value: () => focused });
}

function installBridge() {
    const notify = vi.fn(async (_notification: ConsoleHostNotification) => true);
    const activations = new Set<(url: string) => void>();
    const host: ConsoleHostBridge = {
        version: 1,
        isSupported: async () => true,
        notify,
        onActivate(callback) {
            activations.add(callback);
            return () => {
                activations.delete(callback);
            };
        },
    };
    return {
        host,
        notify,
        activations,
        activate(url: string) {
            for (const callback of [...activations]) callback(url);
        },
    };
}

function fakeMessageSource() {
    const listeners = new Set<(event: MessageEvent) => void>();
    const source = {
        addEventListener: vi.fn((type: string, listener: (event: MessageEvent) => void) => {
            if (type === "message") listeners.add(listener);
        }),
        removeEventListener: vi.fn((type: string, listener: (event: MessageEvent) => void) => {
            if (type === "message") listeners.delete(listener);
        }),
    } as unknown as ServiceWorkerMessageSource;
    return {
        source,
        listenerCount: () => listeners.size,
        dispatch(data: unknown) {
            for (const listener of [...listeners]) {
                listener({ data } as MessageEvent);
            }
        },
    };
}

function routerWrapper(initial = `/orgs/${ORG}/inbox`) {
    const location = { current: initial };
    function Probe() {
        const current = useLocation();
        location.current = `${current.pathname}${current.search}${current.hash}`;
        return null;
    }
    const wrapper = ({ children }: { children: ReactNode }) =>
        createElement(
            MemoryRouter,
            { initialEntries: [initial] },
            createElement(Probe),
            children,
        );
    return { wrapper, location };
}

type HookProps = {
    org: string | null;
    actor: string | null;
    events: readonly OrgEvent[];
    options?: UseConsoleNotificationsOptions;
};

function renderNotifications(initialProps: HookProps, initialPath = `/orgs/${ORG}/inbox`) {
    const router = routerWrapper(initialPath);
    const view = renderHook(
        (props: HookProps) =>
            useConsoleNotifications(props.org, props.actor, props.events, props.options),
        { initialProps, wrapper: router.wrapper },
    );
    return { ...view, ...router };
}

function pushSubscription() {
    const bytes = base64UrlToBytes(VAPID_PUBLIC);
    return {
        endpoint: ENDPOINT,
        options: { applicationServerKey: bytes.buffer },
        unsubscribe: vi.fn(async () => true),
        toJSON: () => ({
            endpoint: ENDPOINT,
            keys: { p256dh: "p256dh-value", auth: "auth-value" },
        }),
    };
}

function setupActivePush(decisionBody: unknown = { notify: true, notification: messagePayload() }) {
    const notifications = installNotificationConstructor("granted");
    const subscription = pushSubscription();
    const getSubscription = vi.fn(async () => subscription as unknown as PushSubscription);
    const showNotification = vi.fn(async () => undefined);
    const registration = {
        pushManager: { getSubscription, subscribe: vi.fn(async () => subscription) },
        showNotification,
    } as unknown as ServiceWorkerRegistration;
    const serviceWorker = {
        ready: Promise.resolve(registration),
        getRegistration: vi.fn(async () => registration),
        register: vi.fn(async () => registration),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
    } as unknown as ServiceWorkerContainer;
    vi.stubGlobal("Notification", notifications.Notifications);
    vi.stubGlobal("PushManager", class PushManager {});
    vi.stubGlobal("isSecureContext", true);
    vi.stubGlobal("consoleHost", undefined);
    vi.stubGlobal("navigator", {
        userAgent: CHROME_UA,
        serviceWorker,
        permissions: undefined,
    });
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/1`, {
            status: 200,
            body: decisionBody,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/push/key`, {
            status: 200,
            body: { enabled: true, public_key: VAPID_PUBLIC },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`, {
            status: 200,
            body: { registered: true, id: "sub_1" },
        })
        .install();
    writeNotificationPreference(ORG, "on", window.localStorage);
    return { server, registration, serviceWorker, showNotification, notifications };
}

let audio: ReturnType<typeof installAudio>;

beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
    forceLocale("en-US");
    setDocumentVisibility(false);
    setDocumentFocus(true);
    audio = installAudio();
});

afterEach(() => {
    delete (document as unknown as Record<string, unknown>)["hidden"];
    delete (document as unknown as Record<string, unknown>)["visibilityState"];
    delete (document as unknown as Record<string, unknown>)["hasFocus"];
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    window.localStorage.clear();
    window.sessionStorage.clear();
    forceLocale("en-US");
});

describe("localized notification content", () => {
    it("labels known and unknown channels in the active locale", () => {
        expect(localizedChannelLabel("whatsapp")).toBe("WhatsApp");
        expect(localizedChannelLabel("internal")).toBe(enUSPwa.channelInternal);
        expect(localizedChannelLabel("site")).toBe(enUSPwa.channelSite);
        expect(localizedChannelLabel("email")).toBe(enUSPwa.channelEmail);
        expect(localizedChannelLabel("telegram")).toBe("Telegram");
        expect(localizedChannelLabel(undefined)).toBe(enUSPwa.channelGeneric);

        setLocale("pt-BR");
        expect(localizedChannelLabel("internal")).toBe(ptBRPwa.channelInternal);
        expect(localizedChannelLabel("site")).toBe(ptBRPwa.channelSite);
        expect(localizedChannelLabel("email")).toBe(ptBRPwa.channelEmail);
        expect(localizedChannelLabel("")).toBe(ptBRPwa.channelGeneric);
    });

    it("builds message and assignment templates in en-US and pt-BR", () => {
        const values = { department: "Support", channel: "WhatsApp" };
        expect(notificationContent(messagePayload())).toEqual({
            title: fill(enUSPwa.pushTitleMessage, values),
            body: fill(enUSPwa.pushBodyMessage, values),
        });
        expect(notificationContent(assignmentPayload())).toEqual({
            title: fill(enUSPwa.pushTitleAssigned, values),
            body: fill(enUSPwa.pushBodyAssigned, values),
        });

        setLocale("pt-BR");
        expect(notificationContent(messagePayload())).toEqual({
            title: fill(ptBRPwa.pushTitleMessage, values),
            body: fill(ptBRPwa.pushBodyMessage, values),
        });
        expect(notificationContent(assignmentPayload())).toEqual({
            title: fill(ptBRPwa.pushTitleAssigned, values),
            body: fill(ptBRPwa.pushBodyAssigned, values),
        });
    });

    it("falls back to the payload title and body for other kinds", () => {
        expect(
            notificationContent(
                messagePayload({ kind: "other", title: "Custom", body: "Custom body" }),
            ),
        ).toEqual({ title: "Custom", body: "Custom body" });
    });
});

describe("useConsoleNotifications", () => {
    it("does nothing when the decision is notify false", async () => {
        const notifications = installPageOnly();
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/1`, {
                status: 200,
                body: { notify: false },
            })
            .install();
        setDocumentVisibility(true);
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { presenter: { bridge: null, registration: null } },
        });
        await flush();
        unlockAudio();

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: { presenter: { bridge: null, registration: null } },
        });

        await waitFor(() =>
            expect(
                server.callsFor("GET", `/admin/v1/orgs/${ORG}/notifications/events/1`),
            ).toHaveLength(1),
        );
        await flush();
        expect(audio.oscillators).toHaveLength(0);
        expect(notifications.shown).toHaveLength(0);
        expect(server.calls).toHaveLength(1);
    });

    it("chimes only while the document is focused and visible", async () => {
        const notifications = installPageOnly();
        const payload = messagePayload();
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: payload,
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        unlockAudio();

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();

        expect(fetchDecision).toHaveBeenCalledWith(ORG, 1);
        expect(audio.oscillators).toHaveLength(1);
        expect(notifications.shown).toHaveLength(0);
    });

    it("presents one localized OS notification when hidden and page-only", async () => {
        const notifications = installPageOnly();
        const payload = messagePayload();
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: payload,
        }));
        setDocumentVisibility(true);
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        unlockAudio();

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();

        expect(notifications.shown).toHaveLength(1);
        const shown = notifications.shown[0];
        expect(shown?.title).toBe(
            fill(enUSPwa.pushTitleMessage, { department: "Support", channel: "WhatsApp" }),
        );
        expect(shown?.options?.body).toBe(
            fill(enUSPwa.pushBodyMessage, { department: "Support", channel: "WhatsApp" }),
        );
        expect(shown?.options?.tag).toBe("conversation:conv_1");
        expect(shown?.options?.silent).toBe(true);
        expect(shown?.options?.data).toEqual({
            url: `/orgs/${ORG}/inbox/conv_1`,
        });
        expect(audio.oscillators).toHaveLength(1);

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        expect(fetchDecision).toHaveBeenCalledTimes(1);
        expect(notifications.shown).toHaveLength(1);
    });

    it("presents when the document is visible but unfocused", async () => {
        const notifications = installPageOnly();
        setDocumentFocus(false);
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: messagePayload(),
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        unlockAudio();
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        expect(notifications.shown).toHaveLength(1);
    });

    it("marks the OS notification silent only when the chime plays", async () => {
        const notifications = installPageOnly();
        writeInboxSoundEnabled(false);
        setDocumentVisibility(true);
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: messagePayload(),
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        unlockAudio();
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        expect(audio.oscillators).toHaveLength(0);
        expect(notifications.shown).toHaveLength(1);
        expect(notifications.shown[0]?.options?.silent).toBe(false);
    });

    it("skips the presenter when hidden and Web Push covers this org", async () => {
        const push = setupActivePush();
        setDocumentVisibility(true);
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                presenter: {
                    bridge: null,
                    registration: null,
                    notifications: push.notifications.Notifications,
                },
            },
        });
        await waitFor(() =>
            expect(
                push.server.callsFor("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`),
            ).toHaveLength(1),
        );
        await flush();
        unlockAudio();

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                presenter: {
                    bridge: null,
                    registration: null,
                    notifications: push.notifications.Notifications,
                },
            },
        });
        await waitFor(() => expect(audio.oscillators).toHaveLength(1));
        await flush();

        expect(audio.oscillators).toHaveLength(1);
        expect(push.showNotification).not.toHaveBeenCalled();
        expect(push.notifications.shown).toHaveLength(0);
    });

    it("checks the server registration before skipping an active push device", async () => {
        const push = setupActivePush();
        window.localStorage.removeItem(notificationPreferenceKey(ORG));
        setDocumentVisibility(true);
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                presenter: {
                    bridge: null,
                    registration: null,
                    notifications: push.notifications.Notifications,
                },
            },
        });
        await waitFor(() =>
            expect(push.server.callsFor("GET", `/admin/v1/orgs/${ORG}/push/key`)).toHaveLength(1),
        );
        await flush();
        unlockAudio();

        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: {
                presenter: {
                    bridge: null,
                    registration: null,
                    notifications: push.notifications.Notifications,
                },
            },
        });
        await waitFor(() =>
            expect(
                push.server.callsFor("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`),
            ).toHaveLength(1),
        );
        await waitFor(() => expect(audio.oscillators).toHaveLength(1));
        await flush();

        expect(push.showNotification).not.toHaveBeenCalled();
        expect(push.notifications.shown).toHaveLength(0);
    });

    it("triggers reconcile when the service worker reports a subscription change", async () => {
        const push = setupActivePush();
        const messages = fakeMessageSource();
        renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { messageSource: messages.source },
        });
        await waitFor(() =>
            expect(
                push.server.callsFor("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`),
            ).toHaveLength(1),
        );
        await flush();
        act(() => {
            messages.dispatch({ type: "subscription-changed" });
        });
        await waitFor(() =>
            expect(
                push.server.callsFor("POST", `/admin/v1/orgs/${ORG}/push/subscriptions/lookup`),
            ).toHaveLength(2),
        );
        expect(push.server.callsFor("GET", `/admin/v1/orgs/${ORG}/push/key`)).toHaveLength(2);
    });

    it("uses the desktop app bridge when hidden, even with an active push subscription", async () => {
        const bridge = installBridge();
        vi.stubGlobal("consoleHost", bridge.host);
        setDocumentVisibility(true);
        const payload = messagePayload();
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: payload,
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { fetchDecision },
        });
        await flush();
        unlockAudio();
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: { fetchDecision },
        });
        await waitFor(() => expect(bridge.notify).toHaveBeenCalledTimes(1));
        expect(bridge.notify).toHaveBeenCalledWith({
            title: fill(enUSPwa.pushTitleMessage, {
                department: "Support",
                channel: "WhatsApp",
            }),
            body: fill(enUSPwa.pushBodyMessage, {
                department: "Support",
                channel: "WhatsApp",
            }),
            tag: "conversation:conv_1",
            url: `/orgs/${ORG}/inbox/conv_1`,
            silent: true,
        });
        expect(audio.oscillators).toHaveLength(1);
    });

    it("does not present from the bridge while focused and visible", async () => {
        const bridge = installBridge();
        vi.stubGlobal("consoleHost", bridge.host);
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: messagePayload(),
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { fetchDecision },
        });
        await flush();
        unlockAudio();
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [messageEvent(1)],
            options: { fetchDecision },
        });
        await flush();
        expect(audio.oscillators).toHaveLength(1);
        expect(bridge.notify).not.toHaveBeenCalled();
    });

    it("prefilters events and ignores stale ones before calling the decision route", async () => {
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: false,
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { fetchDecision },
        });
        await flush();
        const now = Date.now();
        const stale = messageEvent(10, "conv_1", {
            created_at: now - ALERT_STALE_MS - 1000,
        });
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [
                messageEvent(1, "conv_1", { direction: "out" }),
                messageEvent(2, "conv_1", { author_id: ACTOR_ID }),
                messageEvent(3, "conv_1", { author_id: ACTOR }),
                assignmentEvent(4, "conv_1", { actor_id: ACTOR_ID }),
                assignmentEvent(5, "conv_1", { assignee_id: "user:other" }),
                messageEvent(6, "conv_1"),
                messageEvent(7, "conv_2", { direction: undefined, channel: "internal", author_id: "user:other" }),
                assignmentEvent(8, "conv_3"),
                stale,
                {
                    id: 9,
                    kind: "conversation.updated",
                    conversationId: "conv_1",
                    data: { created_at: now },
                },
            ],
            options: { fetchDecision },
        });
        await flush();
        expect(fetchDecision.mock.calls).toEqual([
            [ORG, 6],
            [ORG, 7],
            [ORG, 8],
        ]);
    });

    it("ignores a stale event without requesting a decision", async () => {
        const notifications = installPageOnly();
        setDocumentVisibility(true);
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(async () => ({
            notify: true,
            notification: messagePayload(),
        }));
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        unlockAudio();
        const stale = messageEvent(1, "conv_1", {
            created_at: Date.now() - ALERT_STALE_MS - 1000,
        });
        view.rerender({
            org: ORG,
            actor: ACTOR_ID,
            events: [stale],
            options: {
                fetchDecision,
                presenter: { bridge: null, registration: null },
            },
        });
        await flush();
        expect(fetchDecision).not.toHaveBeenCalled();
        expect(audio.oscillators).toHaveLength(0);
        expect(notifications.shown).toHaveLength(0);
    });

    it("requests and presents once for a seq across re-renders", async () => {
        const notifications = installPageOnly();
        setDocumentVisibility(true);
        const flight = deferred<NotificationDecision>();
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>(() => flight.promise);
        const options: UseConsoleNotificationsOptions = {
            fetchDecision,
            presenter: { bridge: null, registration: null },
        };
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options,
        });
        await flush();
        unlockAudio();
        const events = [messageEvent(1)];
        view.rerender({ org: ORG, actor: ACTOR_ID, events, options });
        view.rerender({ org: ORG, actor: ACTOR_ID, events: [...events], options });
        expect(fetchDecision).toHaveBeenCalledTimes(1);
        await act(async () => {
            flight.resolve({ notify: true, notification: messagePayload() });
            await flush();
        });
        expect(notifications.shown).toHaveLength(1);
        expect(audio.oscillators).toHaveLength(1);
        view.rerender({ org: ORG, actor: ACTOR_ID, events: [...events], options });
        view.rerender({ org: ORG, actor: ACTOR_ID, events: [...events], options });
        await flush();
        expect(fetchDecision).toHaveBeenCalledTimes(1);
        expect(notifications.shown).toHaveLength(1);
        expect(audio.oscillators).toHaveLength(1);
    });

    it("drops an in-flight decision when the org changes", async () => {
        const notifications = installPageOnly();
        setDocumentVisibility(true);
        const pending = new Map<string, Deferred<NotificationDecision>>();
        const fetchDecision = vi.fn<ConsoleNotificationDecisionSource>((org, seq) => {
            const key = `${org}:${seq}`;
            const flight = deferred<NotificationDecision>();
            pending.set(key, flight);
            return flight.promise;
        });
        const options: UseConsoleNotificationsOptions = {
            fetchDecision,
            presenter: { bridge: null, registration: null },
        };
        const view = renderNotifications({ org: ORG, actor: ACTOR_ID, events: [], options });
        await flush();
        unlockAudio();
        view.rerender({ org: ORG, actor: ACTOR_ID, events: [messageEvent(1)], options });
        await flush();
        expect(pending.has(`${ORG}:1`)).toBe(true);

        view.rerender({ org: ORG_B, actor: ACTOR_ID, events: [], options });
        await flush();
        await act(async () => {
            pending.get(`${ORG}:1`)?.resolve({
                notify: true,
                notification: messagePayload(),
            });
            await flush();
        });
        expect(audio.oscillators).toHaveLength(0);
        expect(notifications.shown).toHaveLength(0);

        view.rerender({ org: ORG_B, actor: ACTOR_ID, events: [messageEvent(2)], options });
        await flush();
        await act(async () => {
            pending.get(`${ORG_B}:2`)?.resolve({
                notify: true,
                notification: messagePayload({
                    org_id: ORG_B,
                    conversation_id: "conv_b",
                    url: `/orgs/${ORG_B}/inbox/conv_b`,
                }),
            });
            await flush();
        });
        expect(audio.oscillators).toHaveLength(1);
        expect(notifications.shown).toHaveLength(1);
        expect(notifications.shown[0]?.options?.tag).toBe("conversation:conv_b");
    });

    it("posts localized templates on boot and when the locale changes", async () => {
        const postMessage = vi.fn();
        const container = {
            ready: Promise.resolve({ active: { postMessage } }),
        } as unknown as ServiceWorkerContainer;
        renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { serviceWorker: container, messageSource: null },
        });
        await waitFor(() => expect(postMessage).toHaveBeenCalledTimes(1));
        expect(postMessage).toHaveBeenLastCalledWith({
            type: "notification-templates",
            version: 1,
            locale: "en-US",
            strings: templateStrings(enUSPwa),
        });

        act(() => setLocale("pt-BR"));
        await waitFor(() => expect(postMessage).toHaveBeenCalledTimes(2));
        expect(postMessage).toHaveBeenLastCalledWith({
            type: "notification-templates",
            version: 1,
            locale: "pt-BR",
            strings: templateStrings(ptBRPwa),
        });
    });

    it("routes service worker clicks and desktop app activation through the router", async () => {
        const bridge = installBridge();
        vi.stubGlobal("consoleHost", bridge.host);
        const messages = fakeMessageSource();
        const view = renderNotifications({
            org: ORG,
            actor: ACTOR_ID,
            events: [],
            options: { messageSource: messages.source },
        });
        await flush();
        expect(bridge.activations.size).toBe(1);

        await act(async () => {
            messages.dispatch({
                type: "notification-click",
                url: `/orgs/${ORG}/inbox/conv_9?tab=chat`,
            });
            await flush();
        });
        expect(view.location.current).toBe(`/orgs/${ORG}/inbox/conv_9?tab=chat`);

        await act(async () => {
            bridge.activate(`/orgs/${ORG}/inbox/conv_7`);
            await flush();
        });
        expect(view.location.current).toBe(`/orgs/${ORG}/inbox/conv_7`);

        view.unmount();
        expect(messages.listenerCount()).toBe(0);
        expect(bridge.activations.size).toBe(0);
    });
});
