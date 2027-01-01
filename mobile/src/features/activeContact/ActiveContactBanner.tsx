import type { ReactNode } from "react";
import { View } from "react-native";
import { IconAlertCircle, IconAlertTriangle, IconInfo } from "../../icons";
import { spacing, useTheme } from "../../theme";
import { AppText, Button, Surface } from "../../ui";

export type ActiveContactBannerTone = "warn" | "danger" | "info";

export type ActiveContactBannerProps = {
    tone: ActiveContactBannerTone;
    title?: string;
    body?: string;
    actionLabel?: string;
    onAction?: () => void;
    icon?: ReactNode;
    testID: string;
};

export function ActiveContactBanner({
    tone,
    title,
    body,
    actionLabel,
    onAction,
    icon,
    testID,
}: ActiveContactBannerProps) {
    const { tokens } = useTheme();
    const toneColor =
        tone === "danger" ? tokens.popDanger : tone === "info" ? tokens.popInfoStrong : tokens.pophAccentInk;
    const defaultIcon =
        tone === "danger" ? (
            <IconAlertTriangle size={16} color={toneColor} />
        ) : tone === "info" ? (
            <IconInfo size={16} color={toneColor} />
        ) : (
            <IconAlertCircle size={16} color={toneColor} />
        );
    return (
        <View
            testID={testID}
            role={tone === "danger" ? "alert" : undefined}
            accessibilityLiveRegion={tone === "danger" ? "assertive" : "polite"}
        >
            <Surface
                tone={tone}
                rounded="button"
                padding="lg"
                style={{ gap: spacing.sm }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "flex-start",
                        gap: spacing.md,
                    }}
                >
                    <View style={{ paddingTop: 2 }}>
                        {icon ?? defaultIcon}
                    </View>
                    <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                        {title === undefined ? null : (
                            <AppText variant="bodyMd" tone="primary">
                                {title}
                            </AppText>
                        )}
                        {body === undefined ? null : (
                            <AppText
                                variant="bodySm"
                                tone={
                                    tone === "danger"
                                        ? "danger"
                                        : tone === "info"
                                          ? "secondary"
                                          : "warning"
                                }
                                style={{ lineHeight: 17 }}
                            >
                                {body}
                            </AppText>
                        )}
                    </View>
                </View>
                {actionLabel === undefined || onAction === undefined ? null : (
                    <Button
                        testID={`${testID}-action`}
                        variant="secondary"
                        size="sm"
                        onPress={onAction}
                    >
                        {actionLabel}
                    </Button>
                )}
            </Surface>
        </View>
    );
}
