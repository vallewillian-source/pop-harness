import { useEffect, useState } from "react";
import { SofaBanner, SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export const INSTALL_DISMISSED_KEY = "poph-console.pwa-install-dismissed";

export type InstallPromptEvent = Event & {
    prompt: () => Promise<void>;
    userChoice?: Promise<{ outcome: "accepted" | "dismissed"; platform: string }>;
};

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
