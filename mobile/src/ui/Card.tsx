import { useState, type ReactNode } from "react";
import { Pressable, View, type StyleProp, type ViewStyle } from "react-native";
import { radii, sizes, spacing, useTheme, type Spacing } from "../theme";
import { focusBorder } from "./focus";

export type CardProps = {
    children?: ReactNode;
    onPress?: () => void;
    disabled?: boolean;
    padding?: keyof Spacing | number;
    accessibilityLabel?: string;
    accessibilityHint?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function Card({
    children,
    onPress,
    disabled = false,
    padding = "xl",
    accessibilityLabel,
    accessibilityHint,
    testID,
    style,
}: CardProps) {
    const { tokens } = useTheme();
    const [focused, setFocused] = useState(false);
    const [hovered, setHovered] = useState(false);
    const resolvedPadding = typeof padding === "number" ? padding : spacing[padding];
    const base = {
        backgroundColor: hovered && !disabled ? tokens.popSurfaceHover : tokens.popSurfaceCard,
        borderRadius: radii.card,
        minHeight: sizes.minTapTarget,
        padding: resolvedPadding,
    };

    if (onPress === undefined) {
        return (
            <View testID={testID} accessibilityLabel={accessibilityLabel} style={[base, style]}>
                {children}
            </View>
        );
    }

    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={accessibilityLabel}
            accessibilityHint={accessibilityHint}
            accessibilityState={{ disabled }}
            disabled={disabled}
            onPress={() => {
                if (disabled) return;
                onPress();
            }}
            onFocus={() => setFocused(true)}
            onBlur={() => {
                setFocused(false);
                setHovered(false);
            }}
            onHoverIn={() => setHovered(true)}
            onHoverOut={() => setHovered(false)}
            style={({ pressed }) => [
                base,
                {
                    backgroundColor:
                        pressed && !disabled
                            ? tokens.popNeutralFillPressed
                            : hovered && !disabled
                              ? tokens.popSurfaceHover
                              : tokens.popSurfaceCard,
                    opacity: disabled ? 0.4 : 1,
                },
                focusBorder(focused, tokens),
                style,
            ]}
        >
            {children}
        </Pressable>
    );
}
