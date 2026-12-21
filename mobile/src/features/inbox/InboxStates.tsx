import type { ReactNode } from "react";
import { View } from "react-native";
import type { OrgEventsStatus } from "@console/hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { IconAlertTriangle, IconSearch } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Button, EmptyState, Skeleton } from "../../ui";

export function InboxListSkeleton() {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="inbox-skeleton"
            accessibilityState={{ busy: true }}
            accessibilityLabel={t("inbox.loadingLabel")}
            style={{ gap: spacing.md, paddingHorizontal: spacing.xl, paddingVertical: spacing.lg }}
        >
            {[0, 1, 2, 3, 4, 5].map((row) => (
                <View
                    key={row}
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.lg,
                        minHeight: 72,
                        paddingVertical: spacing.lg,
                        paddingHorizontal: spacing.lg,
                        borderRadius: radii.card,
                        borderWidth: 1,
                        borderColor: tokens.popLine,
                        backgroundColor: tokens.popSurfaceCard,
                    }}
                >
                    <Skeleton width={40} height={40} radius="avatar" />
                    <View style={{ flex: 1, gap: spacing.sm }}>
                        <Skeleton width={160} height={12} />
                        <Skeleton width="86%" height={11} />
                        <Skeleton width={110} height={10} />
                    </View>
                </View>
            ))}
        </View>
    );
}

export function InboxFeedBanner({
    status,
    onReconnect,
}: {
    status: OrgEventsStatus;
    onReconnect: () => void;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    if (status !== "retrying" && status !== "failed") return null;
    return (
        <View
            testID="inbox-feed-banner"
            accessibilityRole="alert"
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                marginHorizontal: spacing.xl,
                marginBottom: spacing.md,
                paddingHorizontal: spacing.lg,
                paddingVertical: spacing.md,
                borderRadius: radii.button,
                borderWidth: 1,
                borderColor: tokens.popWarnLine,
                backgroundColor: tokens.popWarnSoft,
            }}
        >
            <AppText variant="bodySm" tone="warning" style={{ flex: 1 }}>
                {t("inbox.feedReconnecting")}
            </AppText>
            <Button
                testID="inbox-feed-reconnect"
                variant="subtle"
                size="sm"
                onPress={onReconnect}
            >
                {t("inbox.feedReconnectNow")}
            </Button>
        </View>
    );
}

export function InboxEmptyPanel({
    icon,
    title,
    description,
    actionLabel,
    onAction,
    testID,
}: {
    icon?: ReactNode;
    title: string;
    description: string;
    actionLabel?: string;
    onAction?: () => void;
    testID: string;
}) {
    return (
        <EmptyState
            testID={testID}
            icon={icon}
            title={title}
            description={description}
            action={
                actionLabel === undefined || onAction === undefined ? undefined : (
                    <Button
                        testID={`${testID}-action`}
                        variant="primary"
                        size="sm"
                        onPress={onAction}
                    >
                        {actionLabel}
                    </Button>
                )
            }
        />
    );
}

export function InboxNoResultsPanel({
    title,
    description,
    clearLabel,
    onClear,
}: {
    title: string;
    description: string;
    clearLabel: string;
    onClear: () => void;
}) {
    return (
        <InboxEmptyPanel
            testID="inbox-no-results"
            icon={<IconSearch size={20} />}
            title={title}
            description={description}
            actionLabel={clearLabel}
            onAction={onClear}
        />
    );
}

export function InboxErrorPanel({
    title,
    description,
    retryLabel,
    onRetry,
    testID,
}: {
    title: string;
    description: string;
    retryLabel: string;
    onRetry: () => void;
    testID: string;
}) {
    return (
        <EmptyState
            testID={testID}
            tone="error"
            icon={<IconAlertTriangle size={22} />}
            title={title}
            description={description}
            action={
                <Button
                    testID={`${testID}-retry`}
                    variant="secondary"
                    size="sm"
                    onPress={onRetry}
                >
                    {retryLabel}
                </Button>
            }
        />
    );
}
