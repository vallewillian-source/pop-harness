export const NOTIFICATION_PREFERENCE_PREFIX = "poph-console.notifications.";
export const PROMPT_SNOOZE_PREFIX = "poph-console.notifications.prompt.";
export const PROMPT_SNOOZE_MS = 14 * 24 * 60 * 60 * 1000;

export type DeviceNotificationPreference = "on" | "off" | "unset";

export function notificationPreferenceKey(org: string): string {
    return `${NOTIFICATION_PREFERENCE_PREFIX}${org}`;
}

export function promptSnoozeKey(org: string): string {
    return `${PROMPT_SNOOZE_PREFIX}${org}`;
}

function storageOf(storage?: Storage | null): Storage | null {
    if (storage !== undefined) return storage;
    try {
        return globalThis.localStorage ?? null;
    } catch {
        return null;
    }
}

export function readNotificationPreference(
    org: string,
    storage?: Storage | null,
): DeviceNotificationPreference {
    const store = storageOf(storage);
    if (store === null || org === "") return "unset";
    try {
        const value = store.getItem(notificationPreferenceKey(org));
        if (value === "on" || value === "off") return value;
        return "unset";
    } catch {
        return "unset";
    }
}

export function writeNotificationPreference(
    org: string,
    value: "on" | "off",
    storage?: Storage | null,
): void {
    const store = storageOf(storage);
    if (store === null || org === "") return;
    try {
        store.setItem(notificationPreferenceKey(org), value);
    } catch {
        return;
    }
}

export function readPromptSnoozeUntil(
    org: string,
    storage?: Storage | null,
): number | null {
    const store = storageOf(storage);
    if (store === null || org === "") return null;
    try {
        const raw = store.getItem(promptSnoozeKey(org));
        if (raw === null || raw === "") return null;
        const parsed = Date.parse(raw);
        return Number.isFinite(parsed) ? parsed : null;
    } catch {
        return null;
    }
}

export function writePromptSnoozeUntil(
    org: string,
    until: Date | number,
    storage?: Storage | null,
): void {
    const store = storageOf(storage);
    if (store === null || org === "") return;
    const timestamp = until instanceof Date ? until.getTime() : until;
    const value = Number.isFinite(timestamp)
        ? new Date(timestamp).toISOString()
        : new Date(Date.now() + PROMPT_SNOOZE_MS).toISOString();
    try {
        store.setItem(promptSnoozeKey(org), value);
    } catch {
        return;
    }
}

export function snoozeNotificationPrompt(
    org: string,
    now: Date | number = Date.now(),
    storage?: Storage | null,
): string {
    const base = now instanceof Date ? now.getTime() : now;
    const until = new Date(base + PROMPT_SNOOZE_MS).toISOString();
    const store = storageOf(storage);
    if (store !== null && org !== "") {
        try {
            store.setItem(promptSnoozeKey(org), until);
        } catch {
            return until;
        }
    }
    return until;
}

export function clearPromptSnooze(org: string, storage?: Storage | null): void {
    const store = storageOf(storage);
    if (store === null || org === "") return;
    try {
        store.removeItem(promptSnoozeKey(org));
    } catch {
        return;
    }
}

export function isPromptSnoozed(
    org: string,
    now: number = Date.now(),
    storage?: Storage | null,
): boolean {
    const until = readPromptSnoozeUntil(org, storage);
    return until !== null && until > now;
}

export function shouldOfferNotificationPrompt(
    org: string,
    permission: NotificationPermission,
    now: number = Date.now(),
    storage?: Storage | null,
): boolean {
    if (permission !== "default" && permission !== "granted") return false;
    if (readNotificationPreference(org, storage) !== "unset") return false;
    return !isPromptSnoozed(org, now, storage);
}
