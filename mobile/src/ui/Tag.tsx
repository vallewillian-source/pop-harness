import type { ReactNode } from "react";
import {
    View,
    type StyleProp,
    type TextStyle,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme, type ThemeTokens } from "../theme";
import { AppText } from "./AppText";

export type TagTier = "strong" | "default" | "quiet";
export type TagTone = "neutral" | "accent" | "info" | "success" | "danger";

export type TagProps = {
    children: ReactNode;
    tier?: TagTier;
    tone?: TagTone;
    style?: StyleProp<ViewStyle>;
    textStyle?: StyleProp<TextStyle>;
    testID?: string;
    accessibilityLabel?: string;
};

function tagColors(
    tier: TagTier,
    tone: TagTone,
    tokens: ThemeTokens,
): { backgroundColor: string; color: string } {
    switch (tone) {
        case "accent":
            return { backgroundColor: tokens.popAccentSoft, color: tokens.popWarnText };
        case "info":
            return { backgroundColor: tokens.popInfoSoft, color: tokens.popInfoStrong };
        case "success":
            return { backgroundColor: tokens.popSuccessSoft, color: tokens.popSuccess };
        case "danger":
            return { backgroundColor: tokens.popDangerSoft, color: tokens.popDanger };
        case "neutral":
            return {
                backgroundColor: tokens.popSurfaceRaised,
                color:
                    tier === "strong"
                        ? tokens.popTextPrimary
                        : tier === "default"
                          ? tokens.popTextSecondary
                          : tokens.popTextMuted,
            };
    }
}

export function Tag({
    children,
    tier = "default",
    tone = "neutral",
    style,
    textStyle,
    testID,
    accessibilityLabel,
}: TagProps) {
    const { tokens } = useTheme();
    const colors = tagColors(tier, tone, tokens);
    return (
        <View
            testID={testID}
            accessibilityLabel={accessibilityLabel}
            style={[
                {
                    height: 22,
                    alignSelf: "flex-start",
                    alignItems: "center",
                    justifyContent: "center",
                    paddingHorizontal: spacing.md,
                    borderRadius: radii.chip,
                    backgroundColor: colors.backgroundColor,
                },
                style,
            ]}
        >
            <AppText variant="labelCaps" style={[{ color: colors.color }, textStyle]}>
                {children}
            </AppText>
        </View>
    );
}
