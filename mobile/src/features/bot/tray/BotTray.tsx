import { useState } from "react";
import { View } from "react-native";
import type { AssistantTrayItem } from "@console/api/assistant";
import { useI18n } from "../../../i18n";
import { spacing } from "../../../theme";
import { AppText, Button, Skeleton, Surface, Tag } from "../../../ui";
import { BotReauthSheet } from "../reauth/BotReauthSheet";
import { useBotTray } from "./useBotTray";

export type BotTrayProps = {
    orgId: string;
    threadId: string;
};

type BotTrayItemRowProps = {
    item: AssistantTrayItem;
    busy: boolean;
    onApprove: (itemId: string) => void;
    onDismiss: (itemId: string) => void;
};

function BotTrayItemRow({ item, busy, onApprove, onDismiss }: BotTrayItemRowProps) {
    const { translate } = useI18n();
    const pendingServer = item.kind === "server" && item.state === "pending";
    return (
        <Surface
            testID={`bot-tray-item-${item.id}`}
            tone="raised"
            rounded="item"
            padding="md"
            style={{ gap: spacing.sm }}
        >
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "flex-start",
                    flexWrap: "wrap",
                    gap: spacing.xs,
                }}
            >
                <AppText variant="bodyMd" tone="primary" style={{ flex: 1, minWidth: 120 }}>
                    {item.summary}
                </AppText>
                <Tag tier="quiet" tone="neutral">
                    {item.risk}
                </Tag>
                {item.destructive ? (
                    <Tag tier="quiet" tone="danger">
                        {translate("assistant.trayDestructive")}
                    </Tag>
                ) : null}
                {item.state === "stale" ? (
                    <Tag tier="quiet" tone="neutral">
                        {translate("assistant.trayStale")}
                    </Tag>
                ) : null}
                {item.state === "applied" ? (
                    <Tag tier="quiet" tone="success">
                        {translate("assistant.trayApplied")}
                    </Tag>
                ) : null}
                {item.state === "failed" ? (
                    <Tag tier="quiet" tone="danger">
                        {translate("assistant.trayFailed")}
                    </Tag>
                ) : null}
            </View>
            {item.kind === "ui" ? (
                <AppText
                    testID={`bot-tray-desktop-${item.id}`}
                    variant="bodySm"
                    tone="muted"
                >
                    {translate("bot.trayDesktopOnly")}
                </AppText>
            ) : null}
            {item.diff === null || item.diff === "" ? null : (
                <Surface tone="glass" rounded="item" padding="sm">
                    <AppText
                        testID={`bot-tray-diff-${item.id}`}
                        variant="monoBody"
                        tone="secondary"
                        accessibilityLabel={translate("assistant.trayDiff")}
                    >
                        {item.diff}
                    </AppText>
                </Surface>
            )}
            {pendingServer ? (
                <View style={{ flexDirection: "row", flexWrap: "wrap", gap: spacing.md }}>
                    <Button
                        testID={`bot-tray-approve-${item.id}`}
                        variant="primary"
                        size="sm"
                        disabled={busy}
                        onPress={() => onApprove(item.id)}
                    >
                        {translate("assistant.trayApprove")}
                    </Button>
                    <Button
                        testID={`bot-tray-dismiss-${item.id}`}
                        variant="subtle"
                        size="sm"
                        disabled={busy}
                        accessibilityLabel={translate("bot.trayDismissItem", {
                            summary: item.summary,
                        })}
                        onPress={() => onDismiss(item.id)}
                    >
                        {translate("bot.trayDismiss")}
                    </Button>
                </View>
            ) : null}
        </Surface>
    );
}

export function BotTray({ orgId, threadId }: BotTrayProps) {
    const { translate } = useI18n();
    const {
        items,
        loadState,
        busy,
        actionError,
        reauth,
        reload,
        approve,
        dismiss,
        confirmReauth,
        cancelReauth,
    } = useBotTray(orgId, threadId);
    const [open, setOpen] = useState(false);

    if (loadState === "loading" && items.length === 0) {
        return (
            <Surface
                testID="bot-tray-loading"
                tone="card"
                rounded="card"
                bordered
                padding="md"
            >
                <Skeleton lines={1} />
            </Surface>
        );
    }

    if (loadState === "error" && items.length === 0) {
        return (
            <Surface
                testID="bot-tray-error"
                tone="card"
                rounded="card"
                bordered
                padding="md"
                style={{ gap: spacing.md, alignItems: "flex-start" }}
            >
                <AppText variant="bodySm" tone="danger">
                    {translate("assistant.error")}
                </AppText>
                <Button
                    testID="bot-tray-retry"
                    variant="secondary"
                    size="sm"
                    onPress={reload}
                >
                    {translate("assistant.retry")}
                </Button>
            </Surface>
        );
    }

    if (items.length === 0) return null;

    const pending = items.filter((item) => item.state === "pending");
    const count = pending.length;
    const readyLabel =
        count === 0
            ? translate("assistant.trayAllSettled")
            : count === 1
              ? translate("assistant.trayReadyOne")
              : translate("assistant.trayReadyMany", { count: count });

    return (
        <>
            <Surface
                testID="bot-tray"
                tone="card"
                rounded="card"
                bordered
                padding="md"
                accessibilityLabel={translate("assistant.trayTitle")}
                style={{ gap: spacing.md }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                    }}
                >
                    <AppText
                        testID="bot-tray-count"
                        variant="labelMd"
                        tone="primary"
                        style={{ flex: 1 }}
                    >
                        {readyLabel}
                    </AppText>
                    <Button
                        testID="bot-tray-toggle"
                        variant="subtle"
                        size="sm"
                        onPress={() => setOpen((value) => !value)}
                    >
                        {open
                            ? translate("assistant.trayHide")
                            : translate("assistant.trayReview")}
                    </Button>
                </View>
                {open ? (
                    <View testID="bot-tray-list" style={{ gap: spacing.md }}>
                        {items.map((item) => (
                            <BotTrayItemRow
                                key={item.id}
                                item={item}
                                busy={busy}
                                onApprove={(itemId) => {
                                    void approve([itemId]);
                                }}
                                onDismiss={(itemId) => {
                                    void dismiss(itemId);
                                }}
                            />
                        ))}
                    </View>
                ) : null}
                {actionError === null ? null : (
                    <AppText
                        testID="bot-tray-action-error"
                        role="alert"
                        tone="danger"
                        variant="bodySm"
                    >
                        {actionError}
                    </AppText>
                )}
            </Surface>
            {reauth.open ? (
                <BotReauthSheet
                    visible={reauth.open}
                    busy={reauth.busy}
                    error={reauth.error}
                    onConfirm={(email, password) => {
                        void confirmReauth(email, password);
                    }}
                    onCancel={cancelReauth}
                />
            ) : null}
        </>
    );
}
