import type { ReactNode } from "react";
import {
    Pressable,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme } from "../theme";
import { AppText } from "./AppText";
import { focusRing, useFocusRing } from "./focus";

export type ListRowProps = {
    title: string;
    description?: string;
    meta?: string;
    leading?: ReactNode;
    trailing?: ReactNode;
    onPress?: () => void;
    selected?: boolean;
    unread?: boolean;
    disabled?: boolean;
    accessibilityLabel?: string;
    accessibilityHint?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function ListRow({
    title,
    description,
    meta,
    leading,
    trailing,
    onPress,
    selected = false,
    unread = false,
    disabled = false,
    accessibilityLabel,
    accessibilityHint,
    testID,
    style,
}: ListRowProps) {
    const { tokens, fontFamilies } = useTheme();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const label =
        accessibilityLabel ??
        [title, description].filter((value): value is string => value !== undefined && value !== "").join(", ");
    const content = (
        <>
            {leading === undefined ? null : (
                <View style={{ flexShrink: 0 }}>{leading}</View>
            )}
            <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                <AppText
                    variant="bodyMd"
                    numberOfLines={1}
                    style={{
                        color: selected ? tokens.pophAccentInk : tokens.popTextPrimary,
                        fontFamily:
                            unread || selected
                                ? fontFamilies.sansSemibold
                                : fontFamilies.sansRegular,
                    }}
                >
                    {title}
                </AppText>
                {description === undefined ? null : (
                    <AppText variant="bodySm" tone="secondary" numberOfLines={2}>
                        {description}
                    </AppText>
                )}
            </View>
            {meta === undefined && trailing === undefined ? null : (
                <View style={{ flexShrink: 0, alignItems: "flex-end", gap: spacing.xs }}>
                    {meta === undefined ? null : (
                        <AppText
                            variant="monoBody"
                            tone="muted"
                            style={{ fontSize: 11, lineHeight: 14 }}
                        >
                            {meta}
                        </AppText>
                    )}
                    {trailing}
                </View>
            )}
        </>
    );
    const baseStyle = {
        flexDirection: "row" as const,
        alignItems: "center" as const,
        gap: spacing.lg,
        minHeight: 64,
        paddingVertical: 10,
        paddingHorizontal: spacing.lg,
        borderRadius: radii.item,
        backgroundColor: selected ? tokens.popSurfacePanelActive : "transparent",
        opacity: disabled ? 0.4 : 1,
    };

    if (onPress === undefined) {
        return (
            <View testID={testID} accessibilityLabel={accessibilityLabel} style={[baseStyle, style]}>
                {content}
            </View>
        );
    }

    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={label}
            accessibilityHint={accessibilityHint}
            accessibilityState={{ selected, disabled }}
            disabled={disabled}
            onPress={() => {
                if (disabled) return;
                onPress();
            }}
            onFocus={focusHandlers.onFocus}
            onBlur={focusHandlers.onBlur}
            onPressIn={focusHandlers.onPointerDown}
            style={({ pressed }) => [
                baseStyle,
                {
                    backgroundColor: pressed && !disabled
                        ? tokens.popSurfaceHover
                        : selected
                          ? tokens.popSurfacePanelActive
                          : "transparent",
                },
                focusRing(keyboardFocused, tokens),
                style,
            ]}
        >
            {content}
        </Pressable>
    );
}
