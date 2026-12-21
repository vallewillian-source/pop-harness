import {
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme, type ThemeTokens } from "../theme";
import { AppText } from "./AppText";

export type BadgeTone = "neutral" | "accent" | "danger" | "success" | "info";

export type BadgeProps = {
    count?: number;
    max?: number;
    tone?: BadgeTone;
    dot?: boolean;
    label?: string;
    showZero?: boolean;
    accessibilityLabel?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

function dotColor(tone: BadgeTone, tokens: ThemeTokens): string {
    switch (tone) {
        case "accent":
            return tokens.pophAccentInk;
        case "danger":
            return tokens.popDanger;
        case "success":
            return tokens.popSuccess;
        case "info":
            return tokens.popInfoStrong;
        case "neutral":
            return tokens.popTextMuted;
    }
}

function chipColors(tone: BadgeTone, tokens: ThemeTokens): { backgroundColor: string; color: string } {
    switch (tone) {
        case "accent":
            return { backgroundColor: tokens.popAccent, color: tokens.popAccentText };
        case "danger":
            return { backgroundColor: tokens.popDangerFill, color: tokens.pophAvatarScrimInk };
        case "success":
            return { backgroundColor: tokens.popSuccessSoft, color: tokens.popSuccess };
        case "info":
            return { backgroundColor: tokens.popInfoSoft, color: tokens.popInfoStrong };
        case "neutral":
            return { backgroundColor: tokens.popSurfaceRaised, color: tokens.popTextSecondary };
    }
}

export function Badge({
    count,
    max = 99,
    tone = "neutral",
    dot = false,
    label,
    showZero = false,
    accessibilityLabel,
    testID,
    style,
}: BadgeProps) {
    const { tokens } = useTheme();

    if (count !== undefined) {
        if (count <= 0 && !showZero) return null;
        const text = count > max ? `${max}+` : String(count);
        const colors = chipColors(tone, tokens);
        return (
            <View
                testID={testID}
                accessibilityLabel={accessibilityLabel ?? text}
                style={[
                    {
                        minWidth: 22,
                        height: 22,
                        alignItems: "center",
                        justifyContent: "center",
                        paddingHorizontal: spacing.sm,
                        borderRadius: radii.chip,
                        backgroundColor: colors.backgroundColor,
                    },
                    style,
                ]}
            >
                <AppText
                    variant="monoBody"
                    style={{
                        color: colors.color,
                        fontSize: 10,
                        lineHeight: 12,
                        fontWeight: "700",
                    }}
                >
                    {text}
                </AppText>
            </View>
        );
    }

    if (dot) {
        const circle = (
            <View
                style={{
                    width: 6,
                    height: 6,
                    borderRadius: radii.full,
                    backgroundColor: dotColor(tone, tokens),
                }}
            />
        );
        if (label === undefined) {
            return (
                <View
                    testID={testID}
                    accessible={accessibilityLabel !== undefined}
                    accessibilityLabel={accessibilityLabel}
                    style={style}
                >
                    {circle}
                </View>
            );
        }
        return (
            <View
                testID={testID}
                accessibilityLabel={accessibilityLabel}
                style={[
                    {
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                    },
                    style,
                ]}
            >
                {circle}
                <AppText variant="bodySm" tone="secondary">
                    {label}
                </AppText>
            </View>
        );
    }

    if (label !== undefined) {
        return (
            <View testID={testID} accessibilityLabel={accessibilityLabel} style={style}>
                <AppText variant="bodySm" tone="secondary">
                    {label}
                </AppText>
            </View>
        );
    }

    return null;
}
