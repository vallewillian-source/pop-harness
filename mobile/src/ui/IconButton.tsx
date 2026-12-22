import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode } from "react";
import {
    ActivityIndicator,
    Pressable,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import {
    controlBackground,
    radii,
    sizes,
    usePlane,
    useTheme,
    type Plane,
    type ThemeMode,
    type ThemeTokens,
} from "../theme";
import { focusRing, useFocusRing } from "./focus";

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
    mode: ThemeMode,
    plane: Plane,
    pressed: boolean,
    hovered: boolean,
    focused: boolean,
): { backgroundColor: string; color: string } {
    if (variant === "danger") {
        if (pressed) {
            return {
                backgroundColor: tokens.popDangerFill,
                color: tokens.pophAvatarScrimInk,
            };
        }
        if (hovered) {
            return {
                backgroundColor: tokens.popDangerFillHover,
                color: tokens.pophAvatarScrimInk,
            };
        }
        return {
            backgroundColor: controlBackground(plane, mode, focused ? "active" : "rest"),
            color: focused ? tokens.popTextPrimary : tokens.popTextSecondary,
        };
    }
    const active = pressed || hovered || focused;
    if (variant === "ghost") {
        return {
            backgroundColor: active ? controlBackground(plane, mode, "active") : "transparent",
            color: active ? tokens.popTextPrimary : tokens.popTextSecondary,
        };
    }
    return {
        backgroundColor: controlBackground(plane, mode, active ? "active" : "rest"),
        color: active ? tokens.popTextPrimary : tokens.popTextSecondary,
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
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const { focused, keyboardFocused, focusHandlers } = useFocusRing();
    const [hovered, setHovered] = useState(false);
    const blocked = disabled || loading;
    const side = Math.max(size, sizes.minTapTarget);
    const glyph = icon ?? children;
    const base = stateColors(variant, tokens, mode, plane, false, hovered && !blocked, focused && !blocked);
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
            onFocus={focusHandlers.onFocus}
            onBlur={() => {
                focusHandlers.onBlur();
                setHovered(false);
            }}
            onPressIn={focusHandlers.onPointerDown}
            onHoverIn={() => setHovered(true)}
            onHoverOut={() => setHovered(false)}
            style={({ pressed }) => {
                const colors = stateColors(
                    variant,
                    tokens,
                    mode,
                    plane,
                    pressed && !blocked,
                    hovered && !blocked,
                    focused && !blocked,
                );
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
                    focusRing(keyboardFocused, tokens),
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
