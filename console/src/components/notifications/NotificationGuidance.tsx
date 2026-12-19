import type { SofaStatusTone } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import type { BrowserHint, CapabilityState } from "../../notifications/capability";
import type { DeviceNotificationPreference } from "../../notifications/preferences";
import "../../styles/notifications.css";

export const NOTIFICATION_PREFERENCE_EVENT = "poph-console:notifications-preference";

export function announceNotificationPreferenceChange(): void {
    if (typeof window === "undefined") return;
    window.dispatchEvent(new Event(NOTIFICATION_PREFERENCE_EVENT));
}

export type NotificationStatusView = {
    labelKey: TranslationKey;
    sentenceKey: TranslationKey;
    tone: SofaStatusTone;
    active: boolean;
};

export function isNotificationsActive(
    state: CapabilityState,
    permission: NotificationPermission,
    preference: DeviceNotificationPreference,
): boolean {
    if (state === "insecure" || state === "unsupported") return false;
    if (state === "desktop-app") return preference === "on";
    return preference === "on" && permission === "granted";
}

export function notificationStatusView(
    state: CapabilityState,
    permission: NotificationPermission,
    preference: DeviceNotificationPreference,
): NotificationStatusView {
    if (state === "insecure") {
        return {
            labelKey: "notifications.statusInsecure",
            sentenceKey: "notifications.sentenceInsecure",
            tone: "attention",
            active: false,
        };
    }
    if (state === "unsupported") {
        return {
            labelKey: "notifications.statusUnsupported",
            sentenceKey: "notifications.sentenceUnsupported",
            tone: "muted",
            active: false,
        };
    }
    if (permission === "denied" && state !== "desktop-app") {
        return {
            labelKey: "notifications.statusBlocked",
            sentenceKey: "notifications.sentenceBlocked",
            tone: "danger",
            active: false,
        };
    }
    if (isNotificationsActive(state, permission, preference)) {
        if (state === "desktop-app") {
            return {
                labelKey: "notifications.statusActiveApp",
                sentenceKey: "notifications.sentenceActiveApp",
                tone: "success",
                active: true,
            };
        }
        if (state === "page-only") {
            return {
                labelKey: "notifications.statusActivePage",
                sentenceKey: "notifications.sentenceActivePage",
                tone: "success",
                active: true,
            };
        }
        return {
            labelKey: "notifications.statusActive",
            sentenceKey: "notifications.sentenceActive",
            tone: "success",
            active: true,
        };
    }
    return {
        labelKey: "notifications.statusOff",
        sentenceKey: "notifications.sentenceOff",
        tone: "attention",
        active: false,
    };
}

export function notificationShortStateKey(
    state: CapabilityState,
    permission: NotificationPermission,
    preference: DeviceNotificationPreference,
): TranslationKey {
    if (state === "insecure") return "shell.notificationsInsecure";
    if (state === "unsupported") return "shell.notificationsUnsupported";
    if (permission === "denied" && state !== "desktop-app") {
        return "shell.notificationsBlocked";
    }
    if (isNotificationsActive(state, permission, preference)) {
        return "shell.notificationsEnabled";
    }
    return "shell.notificationsOff";
}

function deniedGuidanceKey(hint: BrowserHint): TranslationKey {
    switch (hint) {
        case "firefox":
            return "notifications.guidanceDeniedFirefox";
        case "brave":
            return "notifications.guidanceDeniedBrave";
        case "safari":
        case "ios-browser":
            return "notifications.guidanceDeniedSafari";
        default:
            return "notifications.guidanceDeniedChrome";
    }
}

export function notificationGuidanceKeys(
    state: CapabilityState,
    hint: BrowserHint,
    permission: NotificationPermission,
    serverEnabled: boolean | null,
): TranslationKey[] {
    if (state === "insecure") return ["notifications.guidanceInsecure"];
    if (state === "unsupported") return ["notifications.guidanceUnsupported"];
    if (permission === "denied" && state !== "desktop-app") {
        const keys: TranslationKey[] = [deniedGuidanceKey(hint)];
        if (hint === "ios-browser") keys.push("notifications.guidanceIos");
        return keys;
    }
    const keys: TranslationKey[] = [];
    if (hint === "ios-browser") keys.push("notifications.guidanceIos");
    if (state === "page-only") {
        if (hint === "brave" && serverEnabled !== false) {
            keys.push("notifications.guidanceBravePush");
        }
        keys.push("notifications.guidancePageOnly");
        if (serverEnabled === false) keys.push("notifications.guidanceServerOff");
        return keys;
    }
    if (state === "desktop-app") {
        keys.push("notifications.guidanceDesktopApp");
        return keys;
    }
    if (serverEnabled === false) keys.push("notifications.guidanceServerOff");
    return keys;
}

export type NotificationGuidanceProps = {
    state: CapabilityState;
    hint: BrowserHint;
    permission: NotificationPermission;
    serverEnabled: boolean | null;
};

export function NotificationGuidance({
    state,
    hint,
    permission,
    serverEnabled,
}: NotificationGuidanceProps) {
    const { translate } = useI18n();
    const keys = notificationGuidanceKeys(state, hint, permission, serverEnabled);
    if (keys.length === 0) return null;
    return (
        <div
            className="poph-notify-guidance"
            role="note"
            aria-label={translate("notifications.guidanceTitle")}
        >
            <p className="poph-notify-guidance__title">{translate("notifications.guidanceTitle")}</p>
            {keys.map((key) => (
                <p className="poph-notify-guidance__text" key={key}>
                    {translate(key)}
                </p>
            ))}
        </div>
    );
}
