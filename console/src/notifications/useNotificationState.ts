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
    readCurrentPushEndpoint,
    readServiceWorkerRegistration,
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
    | "not_supported"
    | "cancelled";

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
    const generationRef = useRef(0);
    const removalPendingRef = useRef<string | null>(null);
    const reconcileFlightRef = useRef<{
        org: string;
        generation: number;
        promise: Promise<ReconcileOutcome>;
    } | null>(null);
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

    const bumpGeneration = useCallback((): number => {
        generationRef.current += 1;
        reconcileFlightRef.current = null;
        return generationRef.current;
    }, []);

    const applyServerEnabled = useCallback((value: boolean | null) => {
        serverEnabledRef.current = value;
        setServerEnabled(value);
    }, []);

    const applyPushUnavailable = useCallback((value: boolean) => {
        pushUnavailableRef.current = value;
        setPushUnavailable(value);
    }, []);

    const reportOutcome = useCallback(
        (org: string, generation: number, outcome: ReconcileOutcome) => {
            if (activeOrgRef.current !== org || generationRef.current !== generation) return;
            if (outcome.ok) {
                setRegistered(outcome.registered);
                setFailure(null);
                if (outcome.registered) {
                    applyPushUnavailable(false);
                    applyServerEnabled(true);
                }
                return;
            }
            if (outcome.reason === "not-enabled" || outcome.reason === "cancelled") return;
            setRegistered(false);
            setFailure(outcome.reason);
            if (outcome.reason === "server-disabled") applyServerEnabled(false);
            if (outcome.reason === "push-service-unavailable") applyPushUnavailable(true);
        },
        [applyPushUnavailable, applyServerEnabled],
    );

    const runReconcile = useCallback(
        async (org: string, generation: number): Promise<ReconcileOutcome> => {
            if (generationRef.current !== generation || activeOrgRef.current !== org) {
                return { ok: false, reason: "cancelled" };
            }
            const currentFlight = reconcileFlightRef.current;
            if (
                currentFlight !== null &&
                currentFlight.org === org &&
                currentFlight.generation === generation
            ) {
                return currentFlight.promise;
            }
            const opts = optionsRef.current;
            const isCancelled = () =>
                generationRef.current !== generation ||
                activeOrgRef.current !== org ||
                readNotificationPreference(org, opts.storage) !== "on";
            const promise = (async (): Promise<ReconcileOutcome> => {
                const outcome = await reconcilePushRegistration(org, {
                    serviceWorker: opts.serviceWorker,
                    hint: detectCapability().hint,
                    storage: opts.storage,
                    notification: opts.notification,
                    isCancelled,
                });
                reportOutcome(org, generation, outcome);
                return outcome;
            })();
            reconcileFlightRef.current = { org, generation, promise };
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

    const runRemoval = useCallback(
        async (
            org: string,
            generation: number,
        ): Promise<{ ok: true; removed: boolean } | { ok: false; reason: RegistrationFailureReason }> => {
            const opts = optionsRef.current;
            const outcome = await removePushRegistration(org, {
                serviceWorker: opts.serviceWorker,
                hint: detectCapability().hint,
            });
            if (activeOrgRef.current !== org || generationRef.current !== generation) {
                return outcome;
            }
            if (outcome.ok) {
                removalPendingRef.current = null;
                setRegistered(false);
                setFailure(null);
            } else {
                removalPendingRef.current = org;
                setFailure(outcome.reason);
            }
            return outcome;
        },
        [],
    );

    useEffect(() => {
        activeOrgRef.current = orgId ?? null;
        const generation = bumpGeneration();
        const opts = optionsRef.current;
        setBusy(false);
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
        const alive = () => !cancelled && activeOrgRef.current === orgId;
        const disposePermission = observeNotificationPermission(
            (next) => {
                if (!alive()) return;
                setPermission(next);
                if (
                    next === "granted" &&
                    readNotificationPreference(orgId, optionsRef.current.storage) === "on" &&
                    detectCapability(true).state === "push"
                ) {
                    void runReconcile(orgId, generationRef.current);
                }
            },
            { notifications: opts.notification, permissions: opts.permissions },
        );
        const onVisibility = () => {
            if (!alive()) return;
            if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
            const currentPreference = readNotificationPreference(
                orgId,
                optionsRef.current.storage,
            );
            if (currentPreference === "off" && removalPendingRef.current === orgId) {
                void runRemoval(orgId, generationRef.current);
                return;
            }
            if (currentPreference !== "on") return;
            if (currentNotificationPermission(optionsRef.current.notification) !== "granted") return;
            if (detectCapability(true).state !== "push") return;
            void runReconcile(orgId, generationRef.current);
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
                    if (!alive()) return;
                    applyServerEnabled(key.enabled && key.public_key !== null && key.public_key !== "");
                })
                .catch(() => undefined);
        }
        if (willReconcile) {
            void runReconcile(orgId, generation);
        } else if (initialPreference === "off" && removalPendingRef.current === orgId) {
            void runRemoval(orgId, generationRef.current);
        }
        return () => {
            cancelled = true;
            generationRef.current += 1;
            reconcileFlightRef.current = null;
            disposePermission();
            if (typeof document !== "undefined") {
                document.removeEventListener("visibilitychange", onVisibility);
            }
        };
    }, [orgId, bumpGeneration, applyPushUnavailable, applyServerEnabled, runReconcile, runRemoval]);

    const reconcile = useCallback(async (): Promise<ReconcileOutcome> => {
        const org = activeOrgRef.current;
        if (!org) return { ok: false, reason: "not-enabled" };
        setPermission(currentNotificationPermission(optionsRef.current.notification));
        const generation = generationRef.current;
        const preference = readNotificationPreference(org, optionsRef.current.storage);
        if (preference === "off" && removalPendingRef.current === org) {
            const outcome = await runRemoval(org, generation);
            if (outcome.ok) {
                return { ok: true, endpoint: "", id: null, registered: false };
            }
            return outcome;
        }
        return runReconcile(org, generation);
    }, [runReconcile, runRemoval]);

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
        const generation = bumpGeneration();
        if (capabilityBefore.state === "desktop-app") {
            writeNotificationPreference(org, "on", opts.storage);
            removalPendingRef.current = null;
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
        if (activeOrgRef.current !== org || generationRef.current !== generation) {
            return {
                ok: false,
                state: capabilityBefore.state,
                registered: false,
                reason: "cancelled",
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
        removalPendingRef.current = null;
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
            const isCancelled = () =>
                generationRef.current !== generation ||
                activeOrgRef.current !== org ||
                readNotificationPreference(org, opts.storage) !== "on";
            const outcome = await registerForPush(org, {
                serviceWorker: opts.serviceWorker,
                hint,
                storage: opts.storage,
                notification: opts.notification,
                isCancelled,
            });
            if (
                activeOrgRef.current !== org ||
                generationRef.current !== generation ||
                (!outcome.ok && outcome.reason === "cancelled")
            ) {
                return {
                    ok: false,
                    state: capabilityBefore.state,
                    registered: false,
                    reason: "cancelled",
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
            if (activeOrgRef.current === org && generationRef.current === generation) {
                setBusy(false);
            }
        }
    }, [applyPushUnavailable, applyServerEnabled, bumpGeneration]);

    const disable = useCallback(async (): Promise<DisableResult> => {
        const org = activeOrgRef.current;
        const opts = optionsRef.current;
        if (!org) return { ok: false, removed: false, reason: "not_supported" };
        const generation = bumpGeneration();
        writeNotificationPreference(org, "off", opts.storage);
        setPreference("off");
        setRegistered(false);
        const capability = detectCapability(
            serverEnabledRef.current !== false && !pushUnavailableRef.current,
        );
        if (
            capability.state === "desktop-app" ||
            capability.state === "insecure" ||
            capability.state === "unsupported"
        ) {
            removalPendingRef.current = null;
            setFailure(null);
            return { ok: true, removed: false, reason: null };
        }
        const outcome = await runRemoval(org, generation);
        if (outcome.ok) {
            return { ok: true, removed: outcome.removed, reason: null };
        }
        return { ok: false, removed: false, reason: outcome.reason };
    }, [bumpGeneration, runRemoval]);

    const sendTest = useCallback(
        async (copy?: TestNotificationCopy): Promise<TestNotificationResult> => {
            const org = activeOrgRef.current;
            const opts = optionsRef.current;
            const generation = generationRef.current;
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
                    const read = await readServiceWorkerRegistration(opts.serviceWorker);
                    if (read.status === "found") environment.registration = read.registration;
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
                const read = await readCurrentPushEndpoint(opts.serviceWorker);
                if (activeOrgRef.current !== org || generationRef.current !== generation) {
                    return { ok: false, channel: "none", status: null, reason: "unavailable" };
                }
                if (read.status === "error") {
                    return { ok: false, channel: "push", status: null, reason: "unavailable" };
                }
                if (read.status === "found") {
                    try {
                        const result = await sendTestPush(org, read.endpoint);
                        return {
                            ok: result.delivered,
                            channel: "push",
                            status: result.status,
                            reason: result.reason,
                        };
                    } catch (error) {
                        if (error instanceof ApiError) {
                            if (error.status === 503 || error.code === "push_disabled") {
                                if (
                                    activeOrgRef.current === org &&
                                    generationRef.current === generation
                                ) {
                                    applyServerEnabled(false);
                                }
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
