import type { ReactNode } from "react";
import {
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { spacing, useTheme } from "../theme";
import { IconAlertTriangle, IconInfo } from "../icons";
import { AppText } from "./AppText";

export type EmptyStateTone = "empty" | "error";

export type EmptyStateProps = {
    tone?: EmptyStateTone;
    icon?: ReactNode;
    title: string;
    description?: string;
    action?: ReactNode;
    secondaryActions?: ReactNode;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function EmptyState({
    tone = "empty",
    icon,
    title,
    description,
    action,
    secondaryActions,
    testID,
    style,
}: EmptyStateProps) {
    const { tokens } = useTheme();
    const isError = tone === "error";
    const tileColor = isError ? tokens.popDanger : tokens.popTextMuted;
    const defaultIcon = isError ? (
        <IconAlertTriangle size={22} color={tileColor} />
    ) : (
        <IconInfo size={22} color={tileColor} />
    );
    return (
        <View
            testID={testID}
            role={isError ? "alert" : undefined}
            accessibilityLiveRegion={isError ? "polite" : undefined}
            style={[
                {
                    alignItems: "center",
                    gap: spacing.md,
                    paddingVertical: spacing.xxxl,
                    paddingHorizontal: spacing.xxl,
                },
                style,
            ]}
        >
            <View
                testID={testID === undefined ? undefined : `${testID}-tile`}
                style={{
                    width: 48,
                    height: 48,
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: 12,
                    backgroundColor: isError ? tokens.popDangerSoft : tokens.popSurfaceRaised,
                }}
            >
                {icon ?? defaultIcon}
            </View>
            <AppText
                variant="titleMd"
                tone="primary"
                align="center"
                accessibilityRole="header"
            >
                {title}
            </AppText>
            {description === undefined ? null : (
                <AppText
                    variant="bodyMd"
                    tone="secondary"
                    align="center"
                    style={{ maxWidth: 340 }}
                >
                    {description}
                </AppText>
            )}
            {action === undefined && secondaryActions === undefined ? null : (
                <View
                    style={{
                        flexDirection: "row",
                        flexWrap: "wrap",
                        alignItems: "center",
                        justifyContent: "center",
                        gap: spacing.md,
                        marginTop: spacing.xs,
                    }}
                >
                    {action}
                    {secondaryActions}
                </View>
            )}
        </View>
    );
}
