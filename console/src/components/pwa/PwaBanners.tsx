import { useEffect, useState } from "react";
import { SofaBanner, SofaButton } from "@sofacoding/sofa-ui";
import { enablePush, storePushSubscriptionId } from "../../api/push";
import { useI18n } from "../../i18n";

export const INSTALL_DISMISSED_KEY = "poph-console.pwa-install-dismissed";
export const PUSH_DISMISSED_KEY = "poph-console.pwa-push-dismissed";

export type InstallPromptEvent = Event & {
    prompt: () => Promise<void>;
    userChoice?: Promise<{ outcome: "accepted" | "dismissed"; platform: string }>;
};

type NotificationPermissionValue = NotificationPermission | null;

function readFlag(key: string): boolean {
    try {
        return globalThis.localStorage?.getItem(key) === "true";
    } catch {
        return false;
    }
}

function writeFlag(key: string): void {
    try {
        globalThis.localStorage?.setItem(key, "true");
    } catch {
        return;
    }
}

export function useInstallPrompt(): InstallPromptEvent | null {
    const [prompt, setPrompt] = useState<InstallPromptEvent | null>(null);

    useEffect(() => {
        if (typeof window === "undefined") return;
        const onPrompt = (event: Event) => {
            event.preventDefault();
            setPrompt(event as InstallPromptEvent);
        };
        window.addEventListener("beforeinstallprompt", onPrompt);
        return () => window.removeEventListener("beforeinstallprompt", onPrompt);
    }, []);

    return prompt;
}

function notificationPermission(): NotificationPermissionValue {
    if (typeof globalThis.Notification === "undefined") return null;
    return globalThis.Notification.permission;
}

export function InstallBanner() {
    const { translate: t } = useI18n();
    const prompt = useInstallPrompt();
    const [dismissed, setDismissed] = useState(() => readFlag(INSTALL_DISMISSED_KEY));
    const [busy, setBusy] = useState(false);

    if (prompt === null || dismissed) return null;

    const dismiss = () => {
        setDismissed(true);
        writeFlag(INSTALL_DISMISSED_KEY);
    };

    const install = async () => {
        setBusy(true);
        try {
            await prompt.prompt();
            const choice = await prompt.userChoice;
            if (choice?.outcome === "accepted") dismiss();
        } finally {
            setBusy(false);
        }
    };

    return (
        <SofaBanner
            className="poph-pwa-banner"
            tone="info"
            dismissLabel={t("pwa.dismiss")}
            onDismiss={dismiss}
            action={
                <SofaButton
                    variant="secondary"
                    size="sm"
                    loading={busy}
                    onClick={() => void install()}
                >
                    {t("pwa.installAction")}
                </SofaButton>
            }
        >
            {t("pwa.installPrompt")}
        </SofaBanner>
    );
}

export function PushBanner({ orgId }: { orgId: string }) {
    const { translate: t } = useI18n();
    const [permission, setPermission] = useState<NotificationPermissionValue>(
        notificationPermission,
    );
    const [dismissed, setDismissed] = useState(() => readFlag(PUSH_DISMISSED_KEY));
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        setPermission(notificationPermission());
    }, [orgId]);

    if (permission === null || permission === "granted" || dismissed) return null;

    const denied = permission === "denied";

    const dismiss = () => {
        setDismissed(true);
        writeFlag(PUSH_DISMISSED_KEY);
    };

    const enable = async () => {
        setBusy(true);
        try {
            const record = await enablePush(orgId);
            if (record !== null) storePushSubscriptionId(orgId, record.id);
        } catch {
            return;
        } finally {
            setPermission(notificationPermission());
            setBusy(false);
        }
    };

    return (
        <SofaBanner
            className="poph-pwa-banner"
            tone={denied ? "warn" : "info"}
            dismissLabel={t("pwa.dismiss")}
            onDismiss={dismiss}
            action={
                denied ? undefined : (
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        loading={busy}
                        onClick={() => void enable()}
                    >
                        {t("pwa.pushEnable")}
                    </SofaButton>
                )
            }
        >
            {denied ? t("pwa.pushDenied") : t("pwa.pushPrompt")}
        </SofaBanner>
    );
}
