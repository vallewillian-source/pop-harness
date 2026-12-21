import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode } from "react";
import {
    ActivityIndicator,
    Pressable,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, sizes, spacing, useTheme, type ThemeTokens } from "../theme";
import { AppText } from "./AppText";
import { focusBorder } from "./focus";

export type ButtonVariant = "primary" | "secondary" | "subtle" | "danger" | "ghost";
export type ButtonSize = "sm" | "md";

export type ButtonProps = {
    children?: ReactNode;
    variant?: ButtonVariant;
    size?: ButtonSize;
    icon?: ReactNode;
    loading?: boolean;
    fullWidth?: boolean;
    disabled?: boolean;
    disabledReason?: string;
    onPress?: () => void;
    accessibilityLabel?: string;
    accessibilityHint?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

type ButtonState = {
    pressed: boolean;
    hovered: boolean;
};

function stateColors(
    variant: ButtonVariant,
    tokens: ThemeTokens,
    { pressed, hovered }: ButtonState,
): { backgroundColor: string; color: string } {
    if (variant === "primary") {
        return {
            backgroundColor: pressed
                ? tokens.popAccentPressed
                : hovered
                  ? tokens.popAccentHover
                  : tokens.popAccent,
            color: tokens.popAccentText,
        };
    }
    if (variant === "secondary") {
        return {
            backgroundColor: pressed
                ? tokens.popNeutralFillPressed
                : hovered
                  ? tokens.popNeutralFillHover
                  : tokens.popNeutralFill,
            color: tokens.popTextPrimary,
        };
    }
    if (variant === "danger") {
        return {
            backgroundColor: pressed
                ? tokens.popDangerFill
                : hovered
                  ? tokens.popDangerFillHover
                  : tokens.popDangerFill,
            color: tokens.pophAvatarScrimInk,
        };
    }
    if (variant === "ghost") {
        return {
            backgroundColor: pressed
                ? tokens.popNeutralFillPressed
                : hovered
                  ? tokens.popSurfaceHover
                  : "transparent",
            color: pressed || hovered ? tokens.popTextPrimary : tokens.popTextSecondary,
        };
    }
    return {
        backgroundColor: pressed
            ? tokens.popNeutralFillPressed
            : hovered
              ? tokens.popSurfaceHover
              : tokens.popSurfaceRaised,
        color: pressed || hovered ? tokens.popTextPrimary : tokens.popTextSecondary,
    };
}

export function Button({
    children,
    variant = "secondary",
    size = "md",
    icon,
    loading = false,
    fullWidth = false,
    disabled = false,
    disabledReason,
    onPress,
    accessibilityLabel,
    accessibilityHint,
    testID,
    style,
}: ButtonProps) {
    const { tokens } = useTheme();
    const [focused, setFocused] = useState(false);
    const [hovered, setHovered] = useState(false);
    const blocked = disabled || loading;
    const label = accessibilityLabel ?? (typeof children === "string" ? children : undefined);
    const idleColor = stateColors(variant, tokens, { pressed: false, hovered: false }).color;
    const renderedIcon =
        icon === undefined || icon === null
            ? null
            : isValidElement(icon)
              ? cloneElement(icon as ReactElement<{ color?: string }>, { color: idleColor })
              : icon;

    return (
        <View
            style={[
                fullWidth ? { alignSelf: "stretch" } : { alignSelf: "flex-start" },
                style,
            ]}
        >
            <Pressable
                testID={testID}
                accessibilityRole="button"
                accessibilityLabel={label}
                accessibilityHint={accessibilityHint ?? disabledReason}
                accessibilityState={{ disabled: blocked, busy: loading }}
                disabled={blocked}
                onPress={() => {
                    if (blocked) return;
                    onPress?.();
                }}
                onFocus={() => setFocused(true)}
                onBlur={() => {
                    setFocused(false);
                    setHovered(false);
                }}
                onHoverIn={() => setHovered(true)}
                onHoverOut={() => setHovered(false)}
                style={({ pressed }) => {
                    const colors = stateColors(variant, tokens, {
                        pressed: pressed && !blocked,
                        hovered: hovered && !blocked,
                    });
                    return [
                        {
                            minHeight: sizes.minTapTarget,
                            minWidth: sizes.minTapTarget,
                            flexDirection: "row",
                            alignItems: "center",
                            justifyContent: "center",
                            gap: size === "sm" ? spacing.sm : spacing.md,
                            paddingHorizontal: size === "sm" ? spacing.lg : spacing.xl,
                            borderRadius: radii.button,
                            backgroundColor: colors.backgroundColor,
                            opacity: disabled ? 0.4 : 1,
                            transform: [{ translateY: pressed && !blocked ? 1 : 0 }],
                            width: fullWidth ? "100%" : undefined,
                        },
                        focusBorder(focused, tokens),
                    ];
                }}
            >
                {loading ? (
                    <ActivityIndicator
                        testID={testID === undefined ? undefined : `${testID}-spinner`}
                        size="small"
                        color={idleColor}
                    />
                ) : (
                    renderedIcon
                )}
                <AppText
                    variant="labelMd"
                    style={{ color: idleColor }}
                    numberOfLines={1}
                >
                    {children}
                </AppText>
            </Pressable>
            {disabledReason === undefined ? null : (
                <AppText
                    testID={testID === undefined ? undefined : `${testID}-reason`}
                    variant="bodySm"
                    tone="muted"
                    style={{ marginTop: spacing.xs }}
                >
                    {disabledReason}
                </AppText>
            )}
        </View>
    );
}
