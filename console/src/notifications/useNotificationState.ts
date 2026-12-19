import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "../api/client";
import { fetchPushKey, sendTestPush } from "../api/push";
import { detectCapability, readConsoleHost, type BrowserHint, type CapabilityState } from "./capability";
import {
    currentNotificationPermission,
    observeNotificationPermission,
    requestNotificationPermission,
    type NotificationPermissionSource,
    type PermissionQuerySource,
} from "./permission";
import { presentNotification, type PresenterEnvironment } from "./presenter";
import {
    readNotificationPreference,
    writeNotificationPreference,
    type DeviceNotificationPreference,
} from "./preferences";
import {
    currentPushEndpoint,
    existingServiceWorkerRegistration,
    reconcilePushRegistration,
    registerForPush,
    removePushRegistration,
    type ReconcileOutcome,
    type RegistrationFailureReason,
} from "./registration";

export type NotificationFailureReason =
    | RegistrationFailureReason
    | "denied"
    | "dismissed"
    | "not_supported";

export type EnableResult = {
    ok: boolean;
    state: CapabilityState;
    registered: boolean;
    reason: NotificationFailureReason | null;
    hint: BrowserHint;
};

export type DisableResult = {
    ok: boolean;
    removed: boolean;
    reason: RegistrationFailureReason | "not_supported" | null;
};

export type TestNotificationCopy = {
    title: string;
    body?: string;
};

export type TestNotificationReason =
    | "ok"
    | "expired"
    | "rejected"
    | "unreachable"
    | "not_registered"
    | "denied"
    | "not_supported"
    | "missing_content"
    | "unavailable"
    | "network"
    | "server_disabled";

export type TestNotificationResult = {
    ok: boolean;
    channel: "push" | "local" | "none";
    status: number | null;
    reason: TestNotificationReason;
};

export type NotificationStateOptions = {
    serviceWorker?: ServiceWorkerContainer;
    storage?: Storage | null;
    notification?: NotificationPermissionSource | null;
    permissions?: PermissionQuerySource | null;
    presenter?: PresenterEnvironment;
};

export type NotificationStateResult = {
    state: CapabilityState;
    hint: BrowserHint;
    permission: NotificationPermission;
    preference: DeviceNotificationPreference;
    registered: boolean;
    serverEnabled: boolean | null;
    busy: boolean;
    failure: NotificationFailureReason | null;
    enable: () => Promise<EnableResult>;
    disable: () => Promise<DisableResult>;
    sendTest: (copy?: TestNotificationCopy) => Promise<TestNotificationResult>;
    reconcile: () => Promise<ReconcileOutcome>;
};

export function useNotificationState(
    orgId: string | null | undefined,
    options: NotificationStateOptions = {},
): NotificationStateResult {
    const activeOrgRef = useRef<string | null>(orgId ?? null);
    const optionsRef = useRef(options);
    optionsRef.current = options;
    const serverEnabledRef = useRef<boolean | null>(null);
    const pushUnavailableRef = useRef(false);
    const reconcileFlightRef = useRef<{ org: string; promise: Promise<ReconcileOutcome> } | null>(null);
    const [permission, setPermission] = useState<NotificationPermission>(() =>
        currentNotificationPermission(options.notification),
    );
    const [preference, setPreference] = useState<DeviceNotificationPreference>(() =>
        orgId ? readNotificationPreference(orgId, options.storage) : "unset",
    );
    const [registered, setRegistered] = useState(false);
    const [serverEnabled, setServerEnabled] = useState<boolean | null>(null);
    const [pushUnavailable, setPushUnavailable] = useState(false);
    const [failure, setFailure] = useState<NotificationFailureReason | null>(null);
    const [busy, setBusy] = useState(false);

    const applyServerEnabled = useCallback((value: boolean | null) => {
        serverEnabledRef.current = value;
        setServerEnabled(value);
    }, []);

    const applyPushUnavailable = useCallback((value: boolean) => {
        pushUnavailableRef.current = value;
        setPushUnavailable(value);
    }, []);

    const reportOutcome = useCallback(
        (org: string, outcome: ReconcileOutcome) => {
            if (activeOrgRef.current !== org) return;
            if (outcome.ok) {
                setRegistered(outcome.registered);
                setFailure(null);
                if (outcome.registered) {
                    applyPushUnavailable(false);
                    applyServerEnabled(true);
                }
                return;
            }
            if (outcome.reason === "not-enabled") return;
            setRegistered(false);
            setFailure(outcome.reason);
            if (outcome.reason === "server-disabled") applyServerEnabled(false);
            if (outcome.reason === "push-service-unavailable") applyPushUnavailable(true);
        },
        [applyPushUnavailable, applyServerEnabled],
    );

    const runReconcile = useCallback(
        async (org: string): Promise<ReconcileOutcome> => {
            const currentFlight = reconcileFlightRef.current;
            if (currentFlight !== null && currentFlight.org === org) {
                return currentFlight.promise;
            }
            const opts = optionsRef.current;
            const promise = (async (): Promise<ReconcileOutcome> => {
                const outcome = await reconcilePushRegistration(org, {
                    serviceWorker: opts.serviceWorker,
                    hint: detectCapability().hint,
                    storage: opts.storage,
                    notification: opts.notification,
                });
                reportOutcome(org, outcome);
                return outcome;
            })();
            reconcileFlightRef.current = { org, promise };
            try {
                return await promise;
            } finally {
                if (reconcileFlightRef.current?.promise === promise) {
                    reconcileFlightRef.current = null;
                }
            }
        },
        [reportOutcome],
    );

    useEffect(() => {
        activeOrgRef.current = orgId ?? null;
        const opts = optionsRef.current;
        if (!orgId) {
            setPreference("unset");
            setPermission(currentNotificationPermission(opts.notification));
            setRegistered(false);
            setFailure(null);
            applyPushUnavailable(false);
            applyServerEnabled(null);
            return;
        }
        const initialPreference = readNotificationPreference(orgId, opts.storage);
        const initialPermission = currentNotificationPermission(opts.notification);
        setPreference(initialPreference);
        setPermission(initialPermission);
        setRegistered(false);
        setFailure(null);
        applyPushUnavailable(false);
        applyServerEnabled(null);
        let cancelled = false;
        const disposePermission = observeNotificationPermission(
            (next) => {
                if (cancelled || activeOrgRef.current !== orgId) return;
                setPermission(next);
                if (
                    next === "granted" &&
                    readNotificationPreference(orgId, optionsRef.current.storage) === "on" &&
                    detectCapability(true).state === "push"
                ) {
                    void runReconcile(orgId);
                }
            },
            { notifications: opts.notification, permissions: opts.permissions },
        );
        const onVisibility = () => {
            if (cancelled || activeOrgRef.current !== orgId) return;
            if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
            if (readNotificationPreference(orgId, optionsRef.current.storage) !== "on") return;
            if (currentNotificationPermission(optionsRef.current.notification) !== "granted") return;
            if (detectCapability(true).state !== "push") return;
            void runReconcile(orgId);
        };
        if (typeof document !== "undefined") {
            document.addEventListener("visibilitychange", onVisibility);
        }
        const browserCanPush = detectCapability(true).state === "push";
        const willReconcile =
            browserCanPush && initialPreference === "on" && initialPermission === "granted";
        if (!willReconcile && browserCanPush) {
            fetchPushKey(orgId)
                .then((key) => {
                    if (cancelled || activeOrgRef.current !== orgId) return;
                    applyServerEnabled(key.enabled && key.public_key !== null && key.public_key !== "");
                })
                .catch(() => undefined);
        }
        if (willReconcile) {
            void runReconcile(orgId);
        }
        return () => {
            cancelled = true;
            disposePermission();
            if (typeof document !== "undefined") {
                document.removeEventListener("visibilitychange", onVisibility);
            }
        };
    }, [orgId, applyPushUnavailable, applyServerEnabled, runReconcile]);

    const reconcile = useCallback(async (): Promise<ReconcileOutcome> => {
        const org = activeOrgRef.current;
        if (!org) return { ok: false, reason: "not-enabled" };
        setPermission(currentNotificationPermission(optionsRef.current.notification));
        return runReconcile(org);
    }, [runReconcile]);

    const enable = useCallback(async (): Promise<EnableResult> => {
        const org = activeOrgRef.current;
        const opts = optionsRef.current;
        const capabilityBefore = detectCapability(
            serverEnabledRef.current !== false && !pushUnavailableRef.current,
        );
        const hint = capabilityBefore.hint;
        if (!org) {
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason: "not_supported",
                hint,
            };
        }
        if (capabilityBefore.state === "desktop-app") {
            writeNotificationPreference(org, "on", opts.storage);
            setPreference("on");
            setFailure(null);
            return {
                ok: true,
                state: "desktop-app",
                registered: false,
                reason: null,
                hint,
            };
        }
        if (capabilityBefore.state === "insecure" || capabilityBefore.state === "unsupported") {
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason: "not_supported",
                hint,
            };
        }
        const pendingPermission = requestNotificationPermission(opts.notification);
        const nextPermission = await pendingPermission;
        if (activeOrgRef.current !== org) {
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason: "dismissed",
                hint,
            };
        }
        setPermission(nextPermission);
        if (nextPermission !== "granted") {
            const reason = nextPermission === "denied" ? "denied" : "dismissed";
            setFailure(reason);
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason,
                hint,
            };
        }
        writeNotificationPreference(org, "on", opts.storage);
        setPreference("on");
        setFailure(null);
        if (capabilityBefore.state === "page-only") {
            const reason = serverEnabledRef.current === false ? "server-disabled" : null;
            if (reason !== null) setFailure(reason);
            return {
                ok: true,
                state: "page-only",
                registered: false,
                reason,
                hint,
            };
        }
        setBusy(true);
        try {
            const outcome = await registerForPush(org, {
                serviceWorker: opts.serviceWorker,
                hint,
                storage: opts.storage,
                notification: opts.notification,
            });
            if (activeOrgRef.current !== org) {
                return {
                    ok: false,
                    state: capabilityBefore.state,
                    registered: false,
                    reason: "dismissed",
                    hint,
                };
            }
            if (outcome.ok) {
                setRegistered(outcome.registered);
                applyPushUnavailable(false);
                applyServerEnabled(true);
                setFailure(null);
                return {
                    ok: true,
                    state: "push",
                    registered: outcome.registered,
                    reason: null,
                    hint,
                };
            }
            setRegistered(false);
            setFailure(outcome.reason);
            if (outcome.reason === "server-disabled") {
                applyServerEnabled(false);
                return {
                    ok: true,
                    state: "page-only",
                    registered: false,
                    reason: "server-disabled",
                    hint,
                };
            }
            if (outcome.reason === "push-service-unavailable") {
                applyPushUnavailable(true);
                return {
                    ok: true,
                    state: "page-only",
                    registered: false,
                    reason: "push-service-unavailable",
                    hint: outcome.hint ?? hint,
                };
            }
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason: outcome.reason,
                hint: outcome.hint ?? hint,
            };
        } finally {
            setBusy(false);
        }
    }, [applyPushUnavailable, applyServerEnabled]);

    const disable = useCallback(async (): Promise<DisableResult> => {
        const org = activeOrgRef.current;
        const opts = optionsRef.current;
        if (!org) return { ok: false, removed: false, reason: "not_supported" };
        writeNotificationPreference(org, "off", opts.storage);
        setPreference("off");
        setRegistered(false);
        setFailure(null);
        const capability = detectCapability(
            serverEnabledRef.current !== false && !pushUnavailableRef.current,
        );
        if (
            capability.state === "desktop-app" ||
            capability.state === "insecure" ||
            capability.state === "unsupported"
        ) {
            return { ok: true, removed: false, reason: null };
        }
        const outcome = await removePushRegistration(org, {
            serviceWorker: opts.serviceWorker,
            hint: capability.hint,
        });
        if (activeOrgRef.current !== org) {
            return {
                ok: outcome.ok,
                removed: outcome.ok ? outcome.removed : false,
                reason: outcome.ok ? null : outcome.reason,
            };
        }
        if (!outcome.ok) {
            setFailure(outcome.reason);
            return { ok: false, removed: false, reason: outcome.reason };
        }
        return { ok: true, removed: outcome.removed, reason: null };
    }, []);

    const sendTest = useCallback(
        async (copy?: TestNotificationCopy): Promise<TestNotificationResult> => {
            const org = activeOrgRef.current;
            const opts = optionsRef.current;
            const capability = detectCapability(
                serverEnabledRef.current !== false && !pushUnavailableRef.current,
            );
            if (
                !org ||
                capability.state === "insecure" ||
                capability.state === "unsupported"
            ) {
                return { ok: false, channel: "none", status: null, reason: "not_supported" };
            }
            const presentLocal = async (): Promise<TestNotificationResult> => {
                if (!copy || typeof copy.title !== "string" || copy.title === "") {
                    return { ok: false, channel: "none", status: null, reason: "missing_content" };
                }
                if (
                    capability.state !== "desktop-app" &&
                    currentNotificationPermission(opts.notification) !== "granted"
                ) {
                    return { ok: false, channel: "none", status: null, reason: "denied" };
                }
                const environment: PresenterEnvironment = { ...(opts.presenter ?? {}) };
                if (environment.bridge === undefined) {
                    const bridge = readConsoleHost();
                    if (bridge !== null) environment.bridge = bridge;
                }
                if (environment.registration === undefined) {
                    environment.registration = await existingServiceWorkerRegistration(
                        opts.serviceWorker,
                    );
                }
                const presented = await presentNotification(
                    {
                        title: copy.title,
                        body: copy.body ?? "",
                        tag: "test",
                        url: "/",
                        silent: false,
                    },
                    environment,
                );
                if (presented.delivered) {
                    return { ok: true, channel: "local", status: null, reason: "ok" };
                }
                return {
                    ok: false,
                    channel: presented.channel === "none" ? "none" : "local",
                    status: null,
                    reason: "unavailable",
                };
            };
            if (capability.state === "push") {
                const endpoint = await currentPushEndpoint(opts.serviceWorker);
                if (endpoint !== null) {
                    try {
                        const result = await sendTestPush(org, endpoint);
                        return {
                            ok: result.delivered,
                            channel: "push",
                            status: result.status,
                            reason: result.reason,
                        };
                    } catch (error) {
                        if (error instanceof ApiError) {
                            if (error.status === 503 || error.code === "push_disabled") {
                                applyServerEnabled(false);
                                return {
                                    ok: false,
                                    channel: "push",
                                    status: error.status,
                                    reason: "server_disabled",
                                };
                            }
                            if (error.status === 0 || error.code === "network") {
                                return {
                                    ok: false,
                                    channel: "push",
                                    status: null,
                                    reason: "network",
                                };
                            }
                        }
                        return {
                            ok: false,
                            channel: "push",
                            status: null,
                            reason: "unavailable",
                        };
                    }
                }
            }
            return presentLocal();
        },
        [applyServerEnabled],
    );

    const capability = detectCapability(serverEnabled !== false && !pushUnavailable);
    return {
        state: capability.state,
        hint: capability.hint,
        permission,
        preference,
        registered,
        serverEnabled,
        busy,
        failure,
        enable,
        disable,
        sendTest,
        reconcile,
    };
}
