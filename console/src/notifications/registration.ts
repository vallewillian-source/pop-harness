import { ApiError, getToken } from "../api/client";
import {
    base64UrlToBytes,
    fetchPushKey,
    lookupPushSubscription,
    registerPushSubscription,
    pushSubscriptionRemovePath,
    removePushSubscriptionByEndpoint,
    sameApplicationServerKey,
    subscriptionPayload,
    type PushKeyStatus,
} from "../api/push";
import { detectCapability, type BrowserHint } from "./capability";
import {
    currentNotificationPermission,
    type NotificationPermissionSource,
} from "./permission";
import { readNotificationPreference } from "./preferences";

export const SERVICE_WORKER_READY_TIMEOUT_MS = 5000;
export const SIGN_OUT_CLEANUP_BUDGET_MS = 2000;

export type RegistrationFailureReason =
    | "push-service-unavailable"
    | "denied"
    | "network"
    | "server-disabled";

export type RegistrationOutcome =
    | { ok: true; endpoint: string; id: string | null; registered: boolean }
    | { ok: false; reason: RegistrationFailureReason; hint?: BrowserHint }
    | { ok: false; reason: "cancelled" };

export type ReconcileOutcome =
    | RegistrationOutcome
    | { ok: false; reason: "not-enabled" };

export type RemoveOutcome =
    | { ok: true; removed: boolean }
    | { ok: false; reason: RegistrationFailureReason };

export type ServiceWorkerRead =
    | { status: "found"; registration: ServiceWorkerRegistration }
    | { status: "absent" }
    | { status: "error"; error: unknown };

export type PushEndpointRead =
    | { status: "found"; endpoint: string; subscription: PushSubscription }
    | { status: "absent" }
    | { status: "error"; error: unknown };

export type RegistrationOptions = {
    serviceWorker?: ServiceWorkerContainer;
    hint?: BrowserHint;
    storage?: Storage | null;
    permission?: NotificationPermission;
    notification?: NotificationPermissionSource | null;
    readyTimeoutMs?: number;
    isCancelled?: () => boolean;
};

const orgWriteQueues = new Map<string, Promise<void>>();

function enqueueOrgWrite<T>(org: string, task: () => Promise<T>): Promise<T> {
    const previous = orgWriteQueues.get(org) ?? Promise.resolve();
    const run = previous.then(task, task);
    const gate = run.then(
        () => undefined,
        () => undefined,
    );
    orgWriteQueues.set(org, gate);
    void gate.then(() => {
        if (orgWriteQueues.get(org) === gate) orgWriteQueues.delete(org);
    });
    return run;
}

type WriteResult<T> = { written: true; value: T } | { written: false };

function writeIfActive<T>(
    org: string,
    isCancelled: () => boolean,
    action: () => Promise<T>,
): Promise<WriteResult<T>> {
    return enqueueOrgWrite<WriteResult<T>>(org, async () => {
        if (isCancelled()) return { written: false };
        const value = await action();
        return { written: true, value };
    });
}

function cancelledOutcome(): { ok: false; reason: "cancelled" } {
    return { ok: false, reason: "cancelled" };
}

function failureHint(hint: BrowserHint): { hint?: BrowserHint } {
    return hint === "brave" ? { hint: "brave" } : {};
}

function pushServiceUnavailable(hint: BrowserHint): RegistrationOutcome {
    return { ok: false, reason: "push-service-unavailable", ...failureHint(hint) };
}

function errorName(error: unknown): string {
    if (error !== null && typeof error === "object" && "name" in error) {
        return String((error as { name?: unknown }).name ?? "");
    }
    return "";
}

function errorMessage(error: unknown): string {
    if (error instanceof Error) return error.message;
    if (error !== null && typeof error === "object" && "message" in error) {
        return String((error as { message?: unknown }).message ?? "");
    }
    return typeof error === "string" ? error : "";
}

export function classifyRegistrationError(
    error: unknown,
    hint: BrowserHint = "unknown",
): { reason: RegistrationFailureReason; hint?: BrowserHint } {
    if (error instanceof ApiError) {
        if (error.status === 503 || error.code === "push_disabled") {
            return { reason: "server-disabled" };
        }
        return { reason: "network" };
    }
    const name = errorName(error);
    const message = errorMessage(error);
    if (name === "NotAllowedError" || name === "SecurityError") {
        return { reason: "denied" };
    }
    if (/\bpermission\b|denied/i.test(message)) {
        return { reason: "denied" };
    }
    if (
        name === "AbortError" ||
        name === "PushServiceError" ||
        /push service|no push service|gcm|fcm|registration failed/i.test(message)
    ) {
        return { reason: "push-service-unavailable", ...failureHint(hint) };
    }
    if (name === "TypeError" || /network|failed to fetch|load failed/i.test(message)) {
        return { reason: "network" };
    }
    return { reason: "push-service-unavailable", ...failureHint(hint) };
}

function containerOf(options: RegistrationOptions): ServiceWorkerContainer | undefined {
    return options.serviceWorker ?? globalThis.navigator?.serviceWorker;
}

export async function readServiceWorkerRegistration(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
): Promise<ServiceWorkerRead> {
    if (!container || typeof container.getRegistration !== "function") {
        return { status: "absent" };
    }
    try {
        const registration = await container.getRegistration();
        return registration === null || registration === undefined
            ? { status: "absent" }
            : { status: "found", registration };
    } catch (error) {
        return { status: "error", error };
    }
}

export async function waitForServiceWorkerRegistration(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
    timeoutMs: number = SERVICE_WORKER_READY_TIMEOUT_MS,
): Promise<ServiceWorkerRegistration | null> {
    if (!container) return null;
    const ready = (container as { ready?: Promise<ServiceWorkerRegistration> }).ready;
    if (ready !== undefined && ready !== null && typeof ready.then === "function") {
        let timer: ReturnType<typeof setTimeout> | null = null;
        try {
            const timeout = new Promise<null>((resolve) => {
                timer = setTimeout(() => resolve(null), timeoutMs);
            });
            const registration = await Promise.race([ready, timeout]);
            return registration ?? null;
        } catch {
            return null;
        } finally {
            if (timer !== null) clearTimeout(timer);
        }
    }
    const read = await readServiceWorkerRegistration(container);
    return read.status === "found" ? read.registration : null;
}

export async function readCurrentPushEndpoint(
    container: ServiceWorkerContainer | null | undefined = globalThis.navigator?.serviceWorker,
): Promise<PushEndpointRead> {
    const read = await readServiceWorkerRegistration(container);
    if (read.status !== "found") return read;
    const pushManager = read.registration.pushManager;
    if (!pushManager || typeof pushManager.getSubscription !== "function") {
        return { status: "absent" };
    }
    try {
        const subscription = await pushManager.getSubscription();
        if (
            subscription === null ||
            subscription === undefined ||
            typeof subscription.endpoint !== "string" ||
            subscription.endpoint === ""
        ) {
            return { status: "absent" };
        }
        return { status: "found", endpoint: subscription.endpoint, subscription };
    } catch (error) {
        return { status: "error", error };
    }
}

export async function registerForPush(
    org: string,
    options: RegistrationOptions = {},
): Promise<RegistrationOutcome> {
    const container = containerOf(options);
    const hint = options.hint ?? detectCapability().hint;
    const isCancelled = () => options.isCancelled?.() === true;
    if (isCancelled()) return cancelledOutcome();
    let key: PushKeyStatus;
    try {
        key = await fetchPushKey(org);
    } catch (error) {
        if (isCancelled()) return cancelledOutcome();
        return { ok: false, ...classifyRegistrationError(error, hint) };
    }
    if (isCancelled()) return cancelledOutcome();
    if (!key.enabled || key.public_key === null || key.public_key === "") {
        return { ok: false, reason: "server-disabled" };
    }
    const registration = await waitForServiceWorkerRegistration(container, options.readyTimeoutMs);
    if (isCancelled()) return cancelledOutcome();
    if (registration === null) return pushServiceUnavailable(hint);
    try {
        const pushManager = registration.pushManager;
        if (
            !pushManager ||
            typeof pushManager.getSubscription !== "function" ||
            typeof pushManager.subscribe !== "function"
        ) {
            return pushServiceUnavailable(hint);
        }
        const existing = await pushManager.getSubscription();
        if (isCancelled()) return cancelledOutcome();
        if (existing !== null && existing !== undefined) {
            const matches = sameApplicationServerKey(
                existing.options?.applicationServerKey ?? null,
                key.public_key,
            );
            if (matches) {
                const found = await lookupPushSubscription(org, existing.endpoint);
                if (isCancelled()) return cancelledOutcome();
                if (found.registered) {
                    return {
                        ok: true,
                        endpoint: existing.endpoint,
                        id: found.id,
                        registered: true,
                    };
                }
                const write = await writeIfActive(org, isCancelled, () =>
                    registerPushSubscription(org, subscriptionPayload(existing)),
                );
                if (!write.written || isCancelled()) return cancelledOutcome();
                const confirmed = await lookupPushSubscription(org, existing.endpoint);
                if (isCancelled()) return cancelledOutcome();
                return {
                    ok: true,
                    endpoint: existing.endpoint,
                    id: confirmed.id ?? found.id ?? write.value.id,
                    registered: confirmed.registered,
                };
            }
            if (isCancelled()) return cancelledOutcome();
            await Promise.resolve()
                .then(() => existing.unsubscribe())
                .catch(() => undefined);
            if (isCancelled()) return cancelledOutcome();
        }
        const subscription = await pushManager.subscribe({
            userVisibleOnly: true,
            applicationServerKey: base64UrlToBytes(key.public_key),
        });
        if (isCancelled()) return cancelledOutcome();
        const write = await writeIfActive(org, isCancelled, () =>
            registerPushSubscription(org, subscriptionPayload(subscription)),
        );
        if (!write.written || isCancelled()) return cancelledOutcome();
        const confirmed = await lookupPushSubscription(org, subscription.endpoint);
        if (isCancelled()) return cancelledOutcome();
        return {
            ok: true,
            endpoint: subscription.endpoint,
            id: confirmed.id ?? write.value.id,
            registered: confirmed.registered,
        };
    } catch (error) {
        if (isCancelled()) return cancelledOutcome();
        return { ok: false, ...classifyRegistrationError(error, hint) };
    }
}

export async function reconcilePushRegistration(
    org: string,
    options: RegistrationOptions = {},
): Promise<ReconcileOutcome> {
    const active = (): boolean => {
        if (options.isCancelled?.() === true) return false;
        const permission =
            options.permission ?? currentNotificationPermission(options.notification);
        if (permission !== "granted") return false;
        return readNotificationPreference(org, options.storage) === "on";
    };
    if (!active()) return { ok: false, reason: "not-enabled" };
    return registerForPush(org, { ...options, isCancelled: () => !active() });
}

export async function removePushRegistration(
    org: string,
    options: RegistrationOptions = {},
): Promise<RemoveOutcome> {
    const hint = options.hint ?? detectCapability().hint;
    const read = await readCurrentPushEndpoint(containerOf(options));
    if (read.status === "error") {
        const classified = classifyRegistrationError(read.error, hint);
        return { ok: false, reason: classified.reason };
    }
    if (read.status === "absent") return { ok: true, removed: false };
    try {
        await enqueueOrgWrite(org, () => removePushSubscriptionByEndpoint(org, read.endpoint));
        return { ok: true, removed: true };
    } catch (error) {
        const classified = classifyRegistrationError(error, hint);
        return { ok: false, reason: classified.reason };
    }
}

async function postSignOutRemoval(
    org: string,
    token: string,
    endpoint: string,
    signal?: AbortSignal,
): Promise<boolean> {
    try {
        const response = await fetch(pushSubscriptionRemovePath(org), {
            method: "POST",
            headers: {
                "content-type": "application/json",
                accept: "application/json",
                authorization: `Bearer ${token}`,
            },
            body: JSON.stringify({ endpoint }),
            ...(signal !== undefined ? { signal } : {}),
        });
        return response.ok;
    } catch {
        return false;
    }
}

export function removePushSubscriptionForSignOut(
    org: string | null | undefined,
    options: {
        serviceWorker?: ServiceWorkerContainer;
        budgetMs?: number;
        token?: string | null;
        endpoint?: string;
    } = {},
): Promise<boolean> {
    if (typeof org !== "string" || org === "") return Promise.resolve(false);
    const token = options.token === undefined ? getToken() : options.token;
    if (token === null || token === "") return Promise.resolve(false);
    if (typeof options.endpoint === "string" && options.endpoint !== "") {
        return postSignOutRemoval(org, token, options.endpoint);
    }
    const budget = options.budgetMs ?? SIGN_OUT_CLEANUP_BUDGET_MS;
    const container = options.serviceWorker ?? globalThis.navigator?.serviceWorker;
    const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
    return new Promise<boolean>((resolve) => {
        let settled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;
        const finish = (value: boolean) => {
            if (settled) return;
            settled = true;
            if (timer !== null) clearTimeout(timer);
            resolve(value);
        };
        timer = setTimeout(() => {
            controller?.abort();
            finish(false);
        }, budget);
        void (async () => {
            try {
                const read = await readCurrentPushEndpoint(container);
                if (settled) return;
                if (read.status !== "found") {
                    finish(false);
                    return;
                }
                const sent = await postSignOutRemoval(
                    org,
                    token,
                    read.endpoint,
                    controller?.signal,
                );
                finish(sent);
            } catch {
                finish(false);
            }
        })();
    });
}
