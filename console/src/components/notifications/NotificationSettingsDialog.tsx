import { useState, type ChangeEvent } from "react";
import { SofaButton, SofaModal, SofaStatusDot, SofaSwitch } from "@sofacoding/sofa-ui";
import { readInboxSoundEnabled, writeInboxSoundEnabled } from "../../hooks/useInboxAlerts";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import {
    useNotificationState,
    type TestNotificationResult,
} from "../../notifications/useNotificationState";
import {
    NotificationGuidance,
    announceNotificationPreferenceChange,
    notificationStatusView,
} from "./NotificationGuidance";
import "../../styles/notifications.css";

export type NotificationSettingsDialogProps = {
    orgId: string;
    open: boolean;
    onOpenChange: (open: boolean) => void;
};

type TestFeedback = {
    tone: "success" | "danger";
    key: TranslationKey;
};

function testFeedback(result: TestNotificationResult, permission: NotificationPermission): TestFeedback {
    if (result.ok) return { tone: "success", key: "notifications.testSent" };
    switch (result.reason) {
        case "denied":
            return {
                tone: "danger",
                key:
                    permission === "default"
                        ? "notifications.testNeedsEnable"
                        : "notifications.testNeedsPermission",
            };
        case "not_registered":
            return { tone: "danger", key: "notifications.testNeedsEnable" };
        case "server_disabled":
            return { tone: "danger", key: "notifications.testServerOff" };
        case "network":
            return { tone: "danger", key: "notifications.testOffline" };
        case "expired":
        case "rejected":
        case "unreachable":
            return { tone: "danger", key: "notifications.testFailed" };
        default:
            return { tone: "danger", key: "notifications.testUnavailable" };
    }
}

export function NotificationSettingsDialog({
    orgId,
    open,
    onOpenChange,
}: NotificationSettingsDialogProps) {
    if (!open) return null;
    return <NotificationSettingsContent orgId={orgId} onOpenChange={onOpenChange} />;
}

function NotificationSettingsContent({
    orgId,
    onOpenChange,
}: {
    orgId: string;
    onOpenChange: (open: boolean) => void;
}) {
    const { translate: t } = useI18n();
    const { state, hint, permission, preference, serverEnabled, busy, enable, disable, sendTest } =
        useNotificationState(orgId);
    const [soundEnabled, setSoundEnabled] = useState<boolean>(() => readInboxSoundEnabled());
    const [pending, setPending] = useState(false);
    const [testing, setTesting] = useState(false);
    const [feedback, setFeedback] = useState<TestFeedback | null>(null);
    const status = notificationStatusView(state, permission, preference);
    const locked = pending || busy;
    const unavailable = state === "insecure" || state === "unsupported";
    const deviceDisabled =
        locked || unavailable || (permission === "denied" && state !== "desktop-app");
    const deviceLabel =
        state === "desktop-app"
            ? t("notifications.appSwitch")
            : t("notifications.deviceSwitch");

    const onDeviceChange = (event: ChangeEvent<HTMLInputElement>) => {
        const next = event.target.checked;
        const pendingAction = next ? enable() : disable();
        setPending(true);
        setFeedback(null);
        void pendingAction
            .then(() => {
                announceNotificationPreferenceChange();
            })
            .finally(() => setPending(false));
    };

    const onSoundChange = (event: ChangeEvent<HTMLInputElement>) => {
        const next = event.target.checked;
        writeInboxSoundEnabled(next);
        setSoundEnabled(next);
    };

    const onTest = () => {
        setTesting(true);
        setFeedback(null);
        void sendTest({
            title: t("notifications.testTitle"),
            body: t("notifications.testBody"),
        })
            .then((result) => setFeedback(testFeedback(result, permission)))
            .catch(() =>
                setFeedback({ tone: "danger", key: "notifications.testUnavailable" }),
            )
            .finally(() => setTesting(false));
    };

    return (
        <SofaModal
            open
            onOpenChange={onOpenChange}
            size="sm"
            id="poph-notify-settings"
            title={t("notifications.dialogTitle")}
            closeLabel={t("notifications.close")}
            className="poph-notify-settings"
            footer={
                <SofaButton variant="secondary" size="sm" onClick={() => onOpenChange(false)}>
                    {t("notifications.close")}
                </SofaButton>
            }
        >
            <div className="poph-notify-settings__body">
                <p className="poph-notify-settings__status">
                    <SofaStatusDot tone={status.tone} />
                    <span className="poph-notify-settings__status-label">
                        {t(status.labelKey)}
                    </span>
                    <span className="poph-notify-settings__status-sentence">
                        {t(status.sentenceKey)}
                    </span>
                </p>
                <div className="poph-notify-settings__switches">
                    <SofaSwitch
                        label={deviceLabel}
                        description={t("notifications.deviceSwitchHint")}
                        checked={status.active}
                        disabled={deviceDisabled}
                        onChange={onDeviceChange}
                    />
                    <SofaSwitch
                        label={t("notifications.soundSwitch")}
                        description={t("notifications.soundSwitchHint")}
                        checked={soundEnabled}
                        onChange={onSoundChange}
                    />
                </div>
                <div className="poph-notify-settings__test">
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        loading={testing}
                        disabled={testing || locked}
                        onClick={onTest}
                    >
                        {t("notifications.sendTest")}
                    </SofaButton>
                    {feedback !== null && (
                        <p
                            className="poph-notify-settings__feedback"
                            role={feedback.tone === "danger" ? "alert" : "status"}
                            data-tone={feedback.tone}
                        >
                            {t(feedback.key)}
                        </p>
                    )}
                </div>
                <NotificationGuidance
                    state={state}
                    hint={hint}
                    permission={permission}
                    serverEnabled={serverEnabled}
                />
            </div>
        </SofaModal>
    );
}
