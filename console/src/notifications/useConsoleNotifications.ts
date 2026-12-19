import { useCallback, useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_MESSAGE_CREATED,
    type OrgEvent,
} from "../api/events";
import {
    fetchNotificationDecision,
    type NotificationDecision,
    type NotificationPayload,
} from "../api/notifications";
import { fetchPushKey, lookupPushSubscription } from "../api/push";
import { sameActor } from "../components/inbox/inboxData";
import { ALERT_STALE_MS, useInboxChime } from "../hooks/useInboxAlerts";
import { translate, useLocale } from "../i18n";
import { readConsoleHost, type ConsoleHostBridge } from "./capability";
import {
    createDecisionQueue,
    MAX_DECISION_CONCURRENCY,
    type DecisionQueue,
    type DecisionQueueResult,
} from "./decisionQueue";
import { readNotificationPreference } from "./preferences";
import {
    notificationPath,
    presentNotification,
    type PresenterEnvironment,
} from "./presenter";
import {
    readCurrentPushEndpoint,
    readServiceWorkerRegistration,
} from "./registration";
import {
    onNotificationClick,
    onSubscriptionChanged,
    postNotificationTemplates,
    type NotificationTemplateStrings,
    type ServiceWorkerMessageSource,
} from "./serviceWorkerChannel";
import {
    useNotificationState,
    type NotificationStateResult,
} from "./useNotificationState";
import type { NotificationPermissionSource, PermissionQuerySource } from "./permission";

type Translate = typeof translate;

export type ConsoleNotificationDecisionSource = (
    org: string,
    seq: number,
) => Promise<NotificationDecision>;

export type UseConsoleNotificationsOptions = {
    fetchDecision?: ConsoleNotificationDecisionSource;
    presenter?: PresenterEnvironment;
    serviceWorker?: ServiceWorkerContainer;
    messageSource?: ServiceWorkerMessageSource | null;
    storage?: Storage | null;
    notification?: NotificationPermissionSource;
    permissions?: PermissionQuerySource;
    now?: () => number;
};

export function localizedChannelLabel(
    channel: unknown,
    t: Translate = translate,
): string {
    if (typeof channel !== "string" || channel.trim() === "") {
        return t("pwa.channelGeneric");
    }
    const normalized = channel.trim().toLowerCase();
    if (normalized === "whatsapp") return t("pwa.channelWhatsapp");
    if (normalized === "internal") return t("pwa.channelInternal");
    if (normalized === "site") return t("pwa.channelSite");
    if (normalized === "email") return t("pwa.channelEmail");
    const trimmed = channel.trim();
    return `${trimmed.charAt(0).toUpperCase()}${trimmed.slice(1)}`;
}

export function notificationContent(
    payload: NotificationPayload,
    t: Translate = translate,
): { title: string; body: string } {
    const department = typeof payload.department === "string" ? payload.department : "";
    const channel = localizedChannelLabel(payload.channel, t);
    if (payload.kind === "message.created") {
        return {
            title: t("pwa.pushTitleMessage", { department, channel }),
            body: t("pwa.pushBodyMessage", { department, channel }),
        };
    }
    if (payload.kind === "assignment.changed") {
        return {
            title: t("pwa.pushTitleAssigned", { department, channel }),
            body: t("pwa.pushBodyAssigned", { department, channel }),
        };
    }
    return {
        title: typeof payload.title === "string" ? payload.title : "",
        body: typeof payload.body === "string" ? payload.body : "",
    };
}

function textField(data: Record<string, unknown>, key: string): string | null {
    const value = data[key];
    return typeof value === "string" && value.trim() !== "" ? value : null;
}

function isStaleEvent(event: OrgEvent, now: number): boolean {
    const createdAt = event.data["created_at"];
    if (typeof createdAt !== "number" || !Number.isFinite(createdAt) || createdAt <= 0) {
        return false;
    }
    return now - createdAt > ALERT_STALE_MS;
}

export function isAlertEvent(
    event: OrgEvent,
    actorId: string | null,
    now: number = Date.now(),
): boolean {
    if (actorId === null || actorId.trim() === "") return false;
    if (isStaleEvent(event, now)) return false;
    if (event.kind === ORG_EVENT_MESSAGE_CREATED) {
        const internal = event.data["channel"] === "internal";
        const inbound = event.data["direction"] === "in";
        if (!internal && !inbound) return false;
        const author = textField(event.data, "author_id");
        if (author !== null && sameActor(author, actorId)) return false;
        return true;
    }
    if (event.kind === ORG_EVENT_ASSIGNMENT_CHANGED) {
        const assignee = textField(event.data, "assignee_id");
        if (assignee === null || !sameActor(assignee, actorId)) return false;
        const actor = textField(event.data, "actor_id");
        if (actor !== null && sameActor(actor, actorId)) return false;
        return true;
    }
    return false;
}

export function isDocumentHiddenOrUnfocused(): boolean {
    if (typeof document === "undefined") return true;
    if (document.hidden === true || document.visibilityState === "hidden") return true;
    if (typeof document.hasFocus === "function") return !document.hasFocus();
    return false;
}

function resolvePresenterEnvironment(base?: PresenterEnvironment): PresenterEnvironment {
    const environment: PresenterEnvironment = { ...(base ?? {}) };
    if (environment.bridge === undefined) {
        const bridge = readConsoleHost();
        if (bridge !== null) environment.bridge = bridge;
    }
    return environment;
}

function devicePreferenceOff(org: string, options: UseConsoleNotificationsOptions): boolean {
    return readNotificationPreference(org, options.storage) === "off";
}

function shouldPresentOsNotification(
    org: string,
    options: UseConsoleNotificationsOptions,
): boolean {
    if (!isDocumentHiddenOrUnfocused()) return false;
    if (devicePreferenceOff(org, options)) return false;
    return true;
}

async function coveredByActivePush(
    org: string,
    state: NotificationStateResult,
    options: UseConsoleNotificationsOptions,
): Promise<boolean> {
    if (state.state === "push" && state.registered) return true;
    if (state.state !== "push") return false;
    try {
        const read = await readCurrentPushEndpoint(options.serviceWorker);
        if (read.status !== "found") return false;
        const key = await fetchPushKey(org);
        if (!key.enabled || key.public_key === null || key.public_key === "") return false;
        const lookup = await lookupPushSubscription(org, read.endpoint);
        return lookup.registered;
    } catch {
        return false;
    }
}

export function useConsoleNotifications(
    orgId: string | null | undefined,
    actorId: string | null,
    events: readonly OrgEvent[],
    options: UseConsoleNotificationsOptions = {},
): void {
    const navigate = useNavigate();
    const navigateRef = useRef(navigate);
    navigateRef.current = navigate;
    const optionsRef = useRef(options);
    optionsRef.current = options;
    const activeOrgRef = useRef<string | null>(orgId ?? null);
    activeOrgRef.current = orgId ?? null;
    const mountedRef = useRef(true);
    const locale = useLocale();
    const chime = useInboxChime();
    const chimeRef = useRef(chime);
    chimeRef.current = chime;
    const notificationOptions = {
        serviceWorker: options.serviceWorker,
        storage: options.storage,
        notification: options.notification,
        permissions: options.permissions,
        presenter: options.presenter,
    };
    const notificationState = useNotificationState(orgId ?? null, notificationOptions);
    const notificationStateRef = useRef(notificationState);
    notificationStateRef.current = notificationState;
    const reconcileRef = useRef(notificationState.reconcile);
    reconcileRef.current = notificationState.reconcile;
    const trackerRef = useRef<{ key: string | null; ids: Set<number> }>({
        key: null,
        ids: new Set<number>(),
    });
    const queueRef = useRef<DecisionQueue | null>(null);
    const handleDecisionRef = useRef<
        (result: DecisionQueueResult<NotificationDecision>) => void
    >(() => undefined);
    if (queueRef.current === null) {
        queueRef.current = createDecisionQueue<NotificationDecision>({
            maxInFlight: MAX_DECISION_CONCURRENCY,
            fetch: (org, seq) => {
                const injected = optionsRef.current.fetchDecision;
                return injected !== undefined
                    ? injected(org, seq)
                    : fetchNotificationDecision(org, seq);
            },
            onResult: (result) => handleDecisionRef.current(result),
        });
    }

    const handleDecision = useCallback((result: DecisionQueueResult<NotificationDecision>) => {
        if (!mountedRef.current) return;
        const currentOrg = activeOrgRef.current;
        if (currentOrg === null || currentOrg !== result.org) return;
        if (result.value.notify !== true) return;
        const payload = result.value.notification;
        const now = optionsRef.current.now ? optionsRef.current.now() : Date.now();
        const chimePlayed = chimeRef.current.play(payload.conversation_id ?? null, now);
        if (!shouldPresentOsNotification(currentOrg, optionsRef.current)) {
            return;
        }
        const state = notificationStateRef.current;
        const serviceWorker = optionsRef.current.serviceWorker;
        const isActive = () => mountedRef.current && activeOrgRef.current === currentOrg;
        const deliver = async () => {
            const environment = resolvePresenterEnvironment(optionsRef.current.presenter);
            if (environment.navigate === undefined) {
                environment.navigate = (url: string) => navigateRef.current(url);
            }
            if (
                (environment.bridge === undefined || environment.bridge === null) &&
                state.state !== "desktop-app"
            ) {
                const covered = await coveredByActivePush(
                    currentOrg,
                    state,
                    optionsRef.current,
                );
                if (!isActive() || covered) return;
            }
            if (
                (environment.bridge === undefined || environment.bridge === null) &&
                environment.registration === undefined
            ) {
                const read = await readServiceWorkerRegistration(serviceWorker);
                if (!isActive()) return;
                if (read.status === "found") environment.registration = read.registration;
            }
            if (!isActive()) return;
            const content = notificationContent(payload);
            await presentNotification(
                {
                    title: content.title,
                    body: content.body,
                    conversationId: payload.conversation_id,
                    url: payload.url,
                    silent: chimePlayed,
                },
                environment,
            );
        };
        void deliver();
    }, []);
    handleDecisionRef.current = handleDecision;

    const messageSource = options.messageSource;
    const optionBridge = options.presenter?.bridge;
    const bridge: ConsoleHostBridge | null =
        optionBridge !== undefined ? optionBridge : readConsoleHost();

    useEffect(() => {
        const stopClick = onNotificationClick((url) => {
            navigateRef.current(notificationPath(url));
        }, messageSource);
        const stopChanged = onSubscriptionChanged(() => {
            void reconcileRef.current();
        }, messageSource);
        const stopActivate =
            bridge !== null && typeof bridge.onActivate === "function"
                ? bridge.onActivate((url) => {
                      navigateRef.current(notificationPath(url));
                  })
                : () => undefined;
        return () => {
            stopClick();
            stopChanged();
            stopActivate();
        };
    }, [bridge, messageSource]);

    useEffect(() => {
        const strings: NotificationTemplateStrings = {
            pushTitleMessage: translate("pwa.pushTitleMessage"),
            pushBodyMessage: translate("pwa.pushBodyMessage"),
            pushTitleAssigned: translate("pwa.pushTitleAssigned"),
            pushBodyAssigned: translate("pwa.pushBodyAssigned"),
        };
        void postNotificationTemplates(
            { locale, strings },
            optionsRef.current.serviceWorker,
        );
    }, [locale]);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
            queueRef.current?.dispose();
        };
    }, []);

    useEffect(() => {
        const queue = queueRef.current;
        if (queue === null) return;
        const currentOrg = orgId ?? null;
        const chosenActor = actorId !== null && actorId.trim() !== "" ? actorId : null;
        if (currentOrg === null || currentOrg === "" || chosenActor === null) {
            trackerRef.current = { key: null, ids: new Set<number>() };
            queue.setOrg(null);
            chimeRef.current.reset();
            return;
        }
        const key = `${currentOrg}\u0000${chosenActor}`;
        const tracker = trackerRef.current;
        if (tracker.key !== key) {
            queue.setOrg(null);
            queue.setOrg(currentOrg);
            chimeRef.current.reset();
            trackerRef.current = { key, ids: new Set(events.map((event) => event.id)) };
            return;
        }
        queue.setOrg(currentOrg);
        const fresh: OrgEvent[] = [];
        for (const event of events) {
            if (tracker.ids.has(event.id)) continue;
            tracker.ids.add(event.id);
            fresh.push(event);
        }
        if (fresh.length === 0) return;
        const now = optionsRef.current.now ? optionsRef.current.now() : Date.now();
        for (const event of fresh) {
            if (!isAlertEvent(event, chosenActor, now)) continue;
            queue.enqueue(currentOrg, event.id);
        }
    }, [orgId, actorId, events]);
}
