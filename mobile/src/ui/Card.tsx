import { useState, type ReactNode } from "react";
import { Pressable, View, type StyleProp, type ViewStyle } from "react-native";
import { PlaneProvider, radii, sizes, spacing, useTheme, type Spacing } from "../theme";
import { focusRing, useFocusRing } from "./focus";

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
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const [hovered, setHovered] = useState(false);
    const resolvedPadding = typeof padding === "number" ? padding : spacing[padding];
    const base = {
        backgroundColor: hovered && !disabled ? tokens.popSurfaceHover : tokens.popSurfaceCard,
        borderRadius: radii.card,
        minHeight: sizes.minTapTarget,
        padding: resolvedPadding,
    };
    const content = <PlaneProvider plane="card">{children}</PlaneProvider>;

    if (onPress === undefined) {
        return (
            <View testID={testID} accessibilityLabel={accessibilityLabel} style={[base, style]}>
                {content}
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
            onFocus={focusHandlers.onFocus}
            onBlur={() => {
                focusHandlers.onBlur();
                setHovered(false);
            }}
            onPressIn={focusHandlers.onPointerDown}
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
                focusRing(keyboardFocused, tokens),
                style,
            ]}
        >
            {content}
        </Pressable>
    );
}
