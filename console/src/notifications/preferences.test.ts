import { afterEach, describe, expect, it } from "vitest";
import {
    clearPromptSnooze,
    isPromptSnoozed,
    notificationPreferenceKey,
    promptSnoozeKey,
    PROMPT_SNOOZE_MS,
    readNotificationPreference,
    readPromptSnoozeUntil,
    shouldOfferNotificationPrompt,
    snoozeNotificationPrompt,
    writeNotificationPreference,
    writePromptSnoozeUntil,
} from "./preferences";

afterEach(() => {
    window.localStorage.clear();
});

describe("storage keys", () => {
    it("uses the contract keys per organization", () => {
        expect(notificationPreferenceKey("org-1")).toBe("poph-console.notifications.org-1");
        expect(promptSnoozeKey("org-1")).toBe("poph-console.notifications.prompt.org-1");
    });
});

describe("device preference", () => {
    it("starts unset and stores on or off per organization", () => {
        expect(readNotificationPreference("org-1")).toBe("unset");
        writeNotificationPreference("org-1", "on");
        writeNotificationPreference("org-2", "off");
        expect(readNotificationPreference("org-1")).toBe("on");
        expect(readNotificationPreference("org-2")).toBe("off");
        expect(window.localStorage.getItem("poph-console.notifications.org-1")).toBe("on");
        expect(window.localStorage.getItem("poph-console.notifications.org-2")).toBe("off");
        writeNotificationPreference("org-1", "off");
        expect(readNotificationPreference("org-1")).toBe("off");
    });

    it("ignores unknown stored values and missing storage", () => {
        window.localStorage.setItem("poph-console.notifications.org-1", "maybe");
        expect(readNotificationPreference("org-1")).toBe("unset");
        expect(readNotificationPreference("org-1", null)).toBe("unset");
        expect(() => writeNotificationPreference("org-1", "on", null)).not.toThrow();
    });
});

describe("prompt snooze", () => {
    it("stores an ISO timestamp and treats it as active until it expires", () => {
        const now = Date.parse("2026-01-01T00:00:00.000Z");
        const until = snoozeNotificationPrompt("org-1", now);
        expect(until).toBe(new Date(now + PROMPT_SNOOZE_MS).toISOString());
        expect(window.localStorage.getItem("poph-console.notifications.prompt.org-1")).toBe(until);
        expect(readPromptSnoozeUntil("org-1")).toBe(now + PROMPT_SNOOZE_MS);
        expect(isPromptSnoozed("org-1", now + 1)).toBe(true);
        expect(isPromptSnoozed("org-1", now + PROMPT_SNOOZE_MS)).toBe(false);
        expect(isPromptSnoozed("org-1", now + PROMPT_SNOOZE_MS + 1)).toBe(false);
        clearPromptSnooze("org-1");
        expect(readPromptSnoozeUntil("org-1")).toBeNull();
    });

    it("accepts an explicit until timestamp or date", () => {
        const until = Date.parse("2026-02-01T00:00:00.000Z");
        writePromptSnoozeUntil("org-1", new Date(until));
        expect(readPromptSnoozeUntil("org-1")).toBe(until);
        expect(isPromptSnoozed("org-1", until - 1)).toBe(true);
    });
});

describe("prompt visibility", () => {
    const now = Date.parse("2026-01-01T00:00:00.000Z");

    it("shows the prompt for default or granted with an unset preference", () => {
        expect(shouldOfferNotificationPrompt("org-1", "default", now)).toBe(true);
        expect(shouldOfferNotificationPrompt("org-1", "granted", now)).toBe(true);
    });

    it("hides the prompt when denied or when a preference already exists", () => {
        expect(shouldOfferNotificationPrompt("org-1", "denied", now)).toBe(false);
        writeNotificationPreference("org-1", "on");
        expect(shouldOfferNotificationPrompt("org-1", "default", now)).toBe(false);
        expect(shouldOfferNotificationPrompt("org-1", "granted", now)).toBe(false);
        window.localStorage.clear();
        writeNotificationPreference("org-1", "off");
        expect(shouldOfferNotificationPrompt("org-1", "default", now)).toBe(false);
    });

    it("hides the prompt during the snooze window and shows it again afterwards", () => {
        const until = Date.parse(snoozeNotificationPrompt("org-1", now));
        expect(shouldOfferNotificationPrompt("org-1", "granted", until - 1)).toBe(false);
        expect(shouldOfferNotificationPrompt("org-1", "granted", until + 1)).toBe(true);
    });
});
