import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode } from "react";
import {
    ActivityIndicator,
    Pressable,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, sizes, useTheme, type ThemeTokens } from "../theme";
import { focusBorder } from "./focus";

export type IconButtonVariant = "subtle" | "danger" | "ghost";

export type IconButtonProps = {
    label: string;
    children?: ReactNode;
    icon?: ReactNode;
    variant?: IconButtonVariant;
    size?: number;
    loading?: boolean;
    disabled?: boolean;
    onPress?: () => void;
    accessibilityHint?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

function stateColors(
    variant: IconButtonVariant,
    tokens: ThemeTokens,
    pressed: boolean,
    hovered: boolean,
): { backgroundColor: string; color: string } {
    if (variant === "danger") {
        return {
            backgroundColor: pressed
                ? tokens.popDangerFill
                : hovered
                  ? tokens.popDangerFillHover
                  : tokens.popSurfaceRaised,
            color: pressed || hovered ? tokens.pophAvatarScrimInk : tokens.popTextSecondary,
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

export function IconButton({
    label,
    children,
    icon,
    variant = "subtle",
    size = sizes.minTapTarget,
    loading = false,
    disabled = false,
    onPress,
    accessibilityHint,
    testID,
    style,
}: IconButtonProps) {
    const { tokens } = useTheme();
    const [focused, setFocused] = useState(false);
    const [hovered, setHovered] = useState(false);
    const blocked = disabled || loading;
    const side = Math.max(size, sizes.minTapTarget);
    const glyph = icon ?? children;
    const base = stateColors(variant, tokens, false, hovered && !blocked);
    const glyphColor = base.color;
    const renderedGlyph =
        glyph === undefined || glyph === null
            ? null
            : isValidElement(glyph)
              ? cloneElement(glyph as ReactElement<{ color?: string }>, { color: glyphColor })
              : glyph;

    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={label}
            accessibilityHint={accessibilityHint}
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
                const colors = stateColors(variant, tokens, pressed && !blocked, hovered && !blocked);
                return [
                    {
                        width: side,
                        height: side,
                        minWidth: sizes.minTapTarget,
                        minHeight: sizes.minTapTarget,
                        alignItems: "center",
                        justifyContent: "center",
                        borderRadius: radii.avatarSm,
                        backgroundColor: colors.backgroundColor,
                        opacity: disabled ? 0.4 : 1,
                    },
                    focusBorder(focused, tokens),
                    style,
                ];
            }}
        >
            {loading ? (
                <ActivityIndicator
                    testID={testID === undefined ? undefined : `${testID}-spinner`}
                    size="small"
                    color={glyphColor}
                />
            ) : (
                renderedGlyph
            )}
        </Pressable>
    );
}
