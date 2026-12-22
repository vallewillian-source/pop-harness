import { cloneElement, isValidElement, useId, useState, type ReactElement, type ReactNode } from "react";
import {
    Platform,
    TextInput,
    View,
    type StyleProp,
    type TextInputProps,
    type TextStyle,
    type ViewStyle,
} from "react-native";
import { controlBackground, radii, spacing, usePlane, useTheme } from "../theme";
import { IconAlertCircle } from "../icons";
import { AppText } from "./AppText";
import { focusRing, useFocusRing } from "./focus";

export type TextFieldProps = {
    label: string;
    value: string;
    onChangeText: (value: string) => void;
    placeholder?: string;
    hint?: string;
    error?: string;
    required?: boolean;
    hideLabel?: boolean;
    disabled?: boolean;
    disabledReason?: string;
    secureTextEntry?: boolean;
    keyboardType?: TextInputProps["keyboardType"];
    autoCapitalize?: TextInputProps["autoCapitalize"];
    autoComplete?: TextInputProps["autoComplete"];
    textContentType?: TextInputProps["textContentType"];
    returnKeyType?: TextInputProps["returnKeyType"];
    onSubmitEditing?: () => void;
    onFocus?: () => void;
    onBlur?: () => void;
    leftIcon?: ReactNode;
    rightSlot?: ReactNode;
    multiline?: boolean;
    numberOfLines?: number;
    maxLength?: number;
    accessibilityLabel?: string;
    accessibilityHint?: string;
    testID?: string;
    inputTestID?: string;
    style?: StyleProp<ViewStyle>;
};

export function TextField({
    label,
    value,
    onChangeText,
    placeholder,
    hint,
    error,
    required = false,
    hideLabel = false,
    disabled = false,
    disabledReason,
    secureTextEntry,
    keyboardType,
    autoCapitalize,
    autoComplete,
    textContentType,
    returnKeyType,
    onSubmitEditing,
    onFocus,
    onBlur,
    leftIcon,
    rightSlot,
    multiline = false,
    numberOfLines,
    maxLength,
    accessibilityLabel,
    accessibilityHint,
    testID,
    inputTestID,
    style,
}: TextFieldProps) {
    const { tokens, typography, fontFamilies, mode } = useTheme();
    const plane = usePlane();
    const { focused, keyboardFocused, focusHandlers } = useFocusRing();
    const generatedId = useId();
    const labelId = `${generatedId}-label`;
    const invalid = error !== undefined && error !== "";
    const background = invalid
        ? tokens.popDangerSoft
        : controlBackground(plane, mode, focused ? "active" : "rest");
    const labelColor = focused ? tokens.pophAccentInk : tokens.popTextSecondary;
    const inputId = inputTestID ?? (testID === undefined ? undefined : `${testID}-input`);
    const webCaretStyle =
        Platform.OS === "web"
            ? ({ caretColor: tokens.pophAccentInk } as unknown as TextStyle)
            : null;
    const renderedLeftIcon =
        leftIcon === undefined
            ? null
            : isValidElement(leftIcon)
              ? cloneElement(leftIcon as ReactElement<{ color?: string }>, {
                    color: tokens.pophTextMutedStrong,
                })
              : leftIcon;

    return (
        <View testID={testID} style={[{ gap: spacing.sm }, style]}>
            {hideLabel ? null : (
                <View style={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
                    <AppText
                        nativeID={labelId}
                        variant="bodySm"
                        style={{ fontFamily: fontFamilies.sansSemibold, color: labelColor }}
                    >
                        {label}
                    </AppText>
                    {required ? (
                        <AppText variant="bodySm" tone="accentInk">
                            *
                        </AppText>
                    ) : null}
                </View>
            )}
            <View
                testID={testID === undefined ? undefined : `${testID}-box`}
                onTouchStart={focusHandlers.onPointerDown}
                style={[
                    {
                        minHeight: multiline ? 88 : 44,
                        flexDirection: "row",
                        alignItems: multiline ? "flex-start" : "center",
                        gap: 8,
                        paddingHorizontal: 12,
                        paddingVertical: multiline ? 10 : 0,
                        borderRadius: radii.button,
                        backgroundColor: background,
                        opacity: disabled ? 0.4 : 1,
                    },
                    focusRing(keyboardFocused, tokens),
                ]}
            >
                {renderedLeftIcon}
                <TextInput
                    testID={inputId}
                    nativeID={generatedId}
                    accessibilityLabel={accessibilityLabel ?? label}
                    accessibilityHint={error ?? hint ?? disabledReason ?? accessibilityHint}
                    accessibilityLabelledBy={hideLabel ? undefined : labelId}
                    accessibilityState={{ disabled }}
                    editable={!disabled}
                    value={value}
                    onChangeText={onChangeText}
                    placeholder={placeholder}
                    placeholderTextColor={tokens.pophTextMutedStrong}
                    selectionColor={tokens.pophAccentInk}
                    cursorColor={tokens.pophAccentInk}
                    secureTextEntry={secureTextEntry}
                    keyboardType={keyboardType}
                    autoCapitalize={autoCapitalize}
                    autoComplete={autoComplete}
                    textContentType={textContentType}
                    returnKeyType={returnKeyType}
                    onSubmitEditing={onSubmitEditing}
                    onPressIn={focusHandlers.onPointerDown}
                    onFocus={() => {
                        focusHandlers.onFocus();
                        onFocus?.();
                    }}
                    onBlur={() => {
                        focusHandlers.onBlur();
                        onBlur?.();
                    }}
                    multiline={multiline}
                    numberOfLines={numberOfLines}
                    maxLength={maxLength}
                    style={[
                        typography.bodyMd,
                        {
                            flex: 1,
                            minWidth: 0,
                            minHeight: multiline ? 68 : 40,
                            paddingVertical: 0,
                            paddingHorizontal: 0,
                            color: tokens.popTextPrimary,
                            textAlignVertical: multiline ? "top" : "center",
                            outlineWidth: 0,
                            outlineStyle: "solid",
                            outlineColor: "transparent",
                        },
                        webCaretStyle,
                    ]}
                />
                {rightSlot}
            </View>
            {invalid ? (
                <View
                    accessibilityLiveRegion="polite"
                    style={{ flexDirection: "row", alignItems: "center", gap: 4 }}
                >
                    <IconAlertCircle size={14} color={tokens.popDanger} />
                    <AppText testID={testID === undefined ? undefined : `${testID}-error`} variant="bodySm" tone="danger">
                        {error}
                    </AppText>
                </View>
            ) : hint !== undefined ? (
                <AppText testID={testID === undefined ? undefined : `${testID}-hint`} variant="bodySm" tone="muted">
                    {hint}
                </AppText>
            ) : null}
            {disabled && disabledReason !== undefined ? (
                <AppText
                    testID={testID === undefined ? undefined : `${testID}-reason`}
                    variant="bodySm"
                    tone="muted"
                >
                    {disabledReason}
                </AppText>
            ) : null}
        </View>
    );
}
