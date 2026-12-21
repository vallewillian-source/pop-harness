import { cloneElement, isValidElement, useId, useState, type ReactElement, type ReactNode } from "react";
import {
    TextInput,
    View,
    type StyleProp,
    type TextInputProps,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme } from "../theme";
import { IconAlertCircle } from "../icons";
import { AppText } from "./AppText";

export type TextFieldProps = {
    label: string;
    value: string;
    onChangeText: (value: string) => void;
    placeholder?: string;
    hint?: string;
    error?: string;
    required?: boolean;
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
    const { tokens, typography, fontFamilies } = useTheme();
    const [focused, setFocused] = useState(false);
    const generatedId = useId();
    const labelId = `${generatedId}-label`;
    const invalid = error !== undefined && error !== "";
    const borderColor = focused
        ? tokens.pophAccentInk
        : invalid
          ? tokens.popDanger
          : "transparent";
    const inputId = inputTestID ?? (testID === undefined ? undefined : `${testID}-input`);
    const renderedLeftIcon =
        leftIcon === undefined
            ? null
            : isValidElement(leftIcon)
              ? cloneElement(leftIcon as ReactElement<{ color?: string }>, {
                    color: tokens.popTextMuted,
                })
              : leftIcon;

    return (
        <View testID={testID} style={[{ gap: spacing.sm }, style]}>
            <View style={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
                <AppText
                    nativeID={labelId}
                    variant="bodySm"
                    style={{ fontFamily: fontFamilies.sansSemibold, color: tokens.popTextSecondary }}
                >
                    {label}
                </AppText>
                {required ? (
                    <AppText variant="bodySm" tone="accentInk">
                        *
                    </AppText>
                ) : null}
            </View>
            <View
                testID={testID === undefined ? undefined : `${testID}-box`}
                style={{
                    minHeight: multiline ? 88 : 44,
                    flexDirection: "row",
                    alignItems: multiline ? "flex-start" : "center",
                    gap: 8,
                    paddingHorizontal: 12,
                    paddingVertical: multiline ? 10 : 0,
                    borderRadius: radii.button,
                    borderWidth: 2,
                    borderColor,
                    backgroundColor: tokens.popSurfaceGlass,
                    opacity: disabled ? 0.4 : 1,
                }}
            >
                {renderedLeftIcon}
                <TextInput
                    testID={inputId}
                    nativeID={generatedId}
                    accessibilityLabel={accessibilityLabel ?? label}
                    accessibilityHint={error ?? hint ?? disabledReason ?? accessibilityHint}
                    accessibilityLabelledBy={labelId}
                    accessibilityState={{ disabled }}
                    editable={!disabled}
                    value={value}
                    onChangeText={onChangeText}
                    placeholder={placeholder}
                    placeholderTextColor={tokens.popTextMuted}
                    secureTextEntry={secureTextEntry}
                    keyboardType={keyboardType}
                    autoCapitalize={autoCapitalize}
                    autoComplete={autoComplete}
                    textContentType={textContentType}
                    returnKeyType={returnKeyType}
                    onSubmitEditing={onSubmitEditing}
                    onFocus={() => {
                        setFocused(true);
                        onFocus?.();
                    }}
                    onBlur={() => {
                        setFocused(false);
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
                        },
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
