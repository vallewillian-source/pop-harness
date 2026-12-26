import { useEffect, useRef, useState } from "react";
import {
    ActivityIndicator,
    Platform,
    Pressable,
    TextInput,
    View,
    type TextStyle,
    type TextInputKeyPressEvent,
} from "react-native";
import { useI18n } from "../../i18n";
import { IconEmoji, IconPause, IconSend } from "../../icons";
import { controlBackground, radii, spacing, usePlane, useTheme } from "../../theme";
import { AppText, IconButton, type AppTextTone } from "../../ui";
import { focusRing, useFocusRing } from "../../ui/focus";
import { PaperclipIcon } from "./AttachmentTray";
import { EmojiSheet } from "./emoji/EmojiSheet";
import {
    MESSAGE_BAR_RESTING_HEIGHT,
    MESSAGE_FIELD_HORIZONTAL_PADDING,
    MESSAGE_FIELD_RADIUS,
    MESSAGE_FIELD_RESTING_HEIGHT,
    MESSAGE_FIELD_VERTICAL_PADDING,
    shouldSubmitOnKey,
    useMessageBar,
    type MessageSelection,
} from "./useMessageBar";

export type MessageBarNoticeTone = "muted" | "warning" | "danger" | "success";

export type MessageBarNotice = {
    key: string;
    text: string;
    tone?: MessageBarNoticeTone;
    actionLabel?: string;
    onAction?: () => void;
    testID?: string;
};

export type MessageBarProps = {
    value: string;
    onChangeText: (value: string) => void;
    onSend: () => void;
    sendLabel: string;
    selection?: MessageSelection | null;
    onSelectionChange?: (selection: MessageSelection) => void;
    contextLine?: string | null;
    notices?: readonly MessageBarNotice[];
    error?: string | null;
    placeholder?: string;
    label?: string;
    sending?: boolean;
    canSend?: boolean;
    hasAttachments?: boolean;
    onAttach?: () => void;
    attachLabel?: string;
    attachDisabled?: boolean;
    submitOnEnter?: boolean;
    stopLabel?: string;
    onStop?: () => void;
    readOnly?: boolean;
    readOnlyNotice?: string;
    focusRequest?: string | number | null;
    testID?: string;
    inputTestID?: string;
    attachTestID?: string;
    emojiTestID?: string;
    sendTestID?: string;
    stopTestID?: string;
};

function resolveNoticeTone(tone: MessageBarNoticeTone | undefined): AppTextTone {
    switch (tone) {
        case "warning":
            return "warning";
        case "danger":
            return "danger";
        case "success":
            return "success";
        default:
            return "muted";
    }
}

export function MessageBar({
    value,
    onChangeText,
    onSend,
    sendLabel,
    selection,
    onSelectionChange,
    contextLine,
    notices = [],
    error = null,
    placeholder,
    label,
    sending = false,
    canSend = true,
    hasAttachments = false,
    onAttach,
    attachLabel,
    attachDisabled = false,
    submitOnEnter = false,
    stopLabel,
    onStop,
    readOnly = false,
    readOnlyNotice,
    focusRequest,
    testID = "message-bar",
    inputTestID,
    attachTestID,
    emojiTestID,
    sendTestID,
    stopTestID,
}: MessageBarProps) {
    const { translate } = useI18n();
    const { tokens, mode, typography } = useTheme();
    const plane = usePlane();
    const ring = useFocusRing();
    const actionRing = useFocusRing();
    const bar = useMessageBar({
        value,
        onChangeText,
        selection,
        onSelectionChange,
    });
    const focusInput = bar.focus;
    const handledFocusRequest = useRef<string | number | null>(null);
    useEffect(() => {
        if (focusRequest === undefined || focusRequest === null || focusRequest === "") return;
        if (handledFocusRequest.current === focusRequest) return;
        handledFocusRequest.current = focusRequest;
        if (readOnly) return;
        focusInput();
    }, [focusInput, focusRequest, readOnly]);
    const [emojiOpen, setEmojiOpen] = useState(false);
    const restoreAfterEmojiRef = useRef(false);
    const resolvedInputTestID = inputTestID ?? `${testID}-input`;
    const resolvedAttachTestID = attachTestID ?? `${testID}-attach`;
    const resolvedEmojiTestID = emojiTestID ?? `${testID}-emoji`;
    const resolvedSendTestID = sendTestID ?? `${testID}-send`;
    const resolvedStopTestID = stopTestID ?? `${testID}-stop`;
    const hasText = value.trim() !== "";
    const hasContent = hasText || hasAttachments;
    const sendAvailable = hasContent && canSend;
    const sendEnabled = sendAvailable && !sending;
    const attachVisible = onAttach !== undefined || attachLabel !== undefined;
    const attachBlocked = attachDisabled || onAttach === undefined;
    const resolvedAttachLabel = attachLabel ?? translate("conversation.attachFile");
    const showStop = stopLabel !== undefined && onStop !== undefined;
    const contextVisible =
        bar.focused &&
        contextLine !== undefined &&
        contextLine !== null &&
        contextLine !== "";
    const showNoticeArea = notices.length > 0 || (error !== undefined && error !== null && error !== "");
    const fieldBackground = controlBackground(plane, mode, bar.focused ? "active" : "rest");

    const openEmoji = () => {
        restoreAfterEmojiRef.current = false;
        bar.blur();
        setEmojiOpen(true);
    };

    const closeEmoji = () => {
        restoreAfterEmojiRef.current = true;
        setEmojiOpen(false);
    };

    const handleEmojiClosed = () => {
        if (!restoreAfterEmojiRef.current) return;
        restoreAfterEmojiRef.current = false;
        bar.restoreFocus();
    };

    const handleSend = () => {
        if (!sendEnabled) return;
        const keepFocus = bar.focused;
        onSend();
        if (keepFocus) {
            try {
                bar.inputRef.current?.focus();
            } catch {
                return;
            }
        }
    };

    const handleKeyPress = (event: TextInputKeyPressEvent) => {
        const native = event.nativeEvent as { key: string; shiftKey?: boolean };
        if (
            !shouldSubmitOnKey({
                key: native.key,
                shiftKey: native.shiftKey,
                submitOnEnter,
            })
        ) {
            return;
        }
        event.preventDefault?.();
        if (sendEnabled) onSend();
    };

    if (readOnly) {
        return (
            <View
                testID={testID}
                style={{
                    backgroundColor: tokens.popSurfacePanel,
                    paddingHorizontal: spacing.md,
                    paddingVertical: spacing.sm,
                    minHeight: MESSAGE_BAR_RESTING_HEIGHT,
                    justifyContent: "center",
                }}
            >
                <View
                    testID={`${testID}-readonly`}
                    style={{
                        minHeight: MESSAGE_FIELD_RESTING_HEIGHT,
                        justifyContent: "center",
                        paddingHorizontal: spacing.xs,
                    }}
                >
                    <AppText variant="bodySm" tone="muted" numberOfLines={1}>
                        {readOnlyNotice ?? ""}
                    </AppText>
                </View>
            </View>
        );
    }

    return (
        <View
            testID={testID}
            style={{
                backgroundColor: tokens.popSurfacePanel,
                paddingHorizontal: spacing.md,
                paddingVertical: spacing.sm,
                minHeight: MESSAGE_BAR_RESTING_HEIGHT,
                justifyContent: "center",
            }}
        >
            {showNoticeArea ? (
                <View style={{ gap: spacing.xs, paddingBottom: spacing.xs }}>
                    {notices.map((notice) => {
                        const noticeTestID = notice.testID ?? `${testID}-notice-${notice.key}`;
                        const danger = notice.tone === "danger";
                        return (
                            <View
                                key={notice.key}
                                testID={noticeTestID}
                                role={danger ? "alert" : undefined}
                                accessibilityLiveRegion={danger ? "assertive" : undefined}
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.sm,
                                }}
                            >
                                <AppText
                                    variant="bodySm"
                                    tone={resolveNoticeTone(notice.tone)}
                                    style={{ flex: 1, minWidth: 0 }}
                                >
                                    {notice.text}
                                </AppText>
                                {notice.actionLabel !== undefined && notice.onAction !== undefined ? (
                                    <Pressable
                                        testID={`${noticeTestID}-action`}
                                        accessibilityRole="button"
                                        accessibilityLabel={notice.actionLabel}
                                        onPress={notice.onAction}
                                        style={{
                                            minHeight: 44,
                                            justifyContent: "center",
                                            paddingHorizontal: spacing.xs,
                                        }}
                                    >
                                        <AppText variant="labelMd" tone="accentInk">
                                            {notice.actionLabel}
                                        </AppText>
                                    </Pressable>
                                ) : null}
                            </View>
                        );
                    })}
                    {error !== undefined && error !== null && error !== "" ? (
                        <View role="alert" accessibilityLiveRegion="assertive">
                            <AppText testID={`${testID}-error`} variant="bodySm" tone="danger">
                                {error}
                            </AppText>
                        </View>
                    ) : null}
                </View>
            ) : null}
            {contextVisible ? (
                <AppText
                    testID={`${testID}-context`}
                    variant="bodySm"
                    tone="secondary"
                    numberOfLines={1}
                    style={{ lineHeight: 16, marginBottom: spacing.xs, paddingHorizontal: spacing.xs }}
                >
                    {contextLine}
                </AppText>
            ) : null}
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "flex-end",
                    gap: spacing.xs,
                }}
            >
                {attachVisible ? (
                    <IconButton
                        testID={resolvedAttachTestID}
                        label={resolvedAttachLabel}
                        variant="ghost"
                        disabled={attachBlocked}
                        onPress={onAttach}
                        style={{ borderRadius: radii.full }}
                    >
                        <PaperclipIcon size={20} />
                    </IconButton>
                ) : null}
                <IconButton
                    testID={resolvedEmojiTestID}
                    label={translate("conversation.emojiButton")}
                    variant="ghost"
                    onPress={openEmoji}
                    style={{ borderRadius: radii.full }}
                >
                    <IconEmoji size={20} />
                </IconButton>
                <View
                    testID={`${testID}-field`}
                    onLayout={bar.handleLayout}
                    style={[
                        {
                            flex: 1,
                            minWidth: 0,
                            height: bar.fieldHeight,
                            borderRadius: MESSAGE_FIELD_RADIUS,
                            backgroundColor: fieldBackground,
                            justifyContent: bar.focused ? "flex-start" : "center",
                            paddingHorizontal: MESSAGE_FIELD_HORIZONTAL_PADDING,
                        },
                        focusRing(ring.keyboardFocused, tokens),
                    ]}
                >
                    <TextInput
                        ref={bar.inputRef}
                        testID={resolvedInputTestID}
                        accessibilityLabel={label ?? translate("conversation.composerLabel")}
                        value={value}
                        onChangeText={bar.handleChangeText}
                        placeholder={placeholder ?? translate("conversation.composerPlaceholder")}
                        placeholderTextColor={tokens.pophTextMutedStrong}
                        selectionColor={tokens.pophAccentInk}
                        cursorColor={tokens.pophAccentInk}
                        selection={bar.inputSelection}
                        multiline
                        scrollEnabled={bar.focused}
                        onFocus={() => {
                            ring.focusHandlers.onFocus();
                            bar.handleFocus();
                        }}
                        onBlur={() => {
                            ring.focusHandlers.onBlur();
                            bar.handleBlur();
                        }}
                        onSelectionChange={bar.handleSelectionChange}
                        onPressIn={ring.focusHandlers.onPointerDown}
                        onKeyPress={handleKeyPress}
                        style={[
                            typography.bodyMd,
                            {
                                flex: 1,
                                minWidth: 0,
                                height: bar.fieldHeight,
                                paddingVertical: bar.focused
                                    ? MESSAGE_FIELD_VERTICAL_PADDING
                                    : 0,
                                paddingHorizontal: 0,
                                color: tokens.popTextPrimary,
                                textAlignVertical: bar.focused ? "top" : "center",
                                backgroundColor: "transparent",
                                outlineWidth: 0,
                                outlineStyle: "solid",
                                outlineColor: "transparent",
                            },
                            Platform.OS === "web"
                                ? ({ caretColor: tokens.pophAccentInk } as TextStyle)
                                : null,
                        ]}
                    />
                </View>
                {showStop ? (
                    <Pressable
                        testID={resolvedStopTestID}
                        accessibilityRole="button"
                        accessibilityLabel={stopLabel}
                        onPress={onStop}
                        onFocus={actionRing.focusHandlers.onFocus}
                        onBlur={actionRing.focusHandlers.onBlur}
                        onPressIn={actionRing.focusHandlers.onPointerDown}
                        style={({ pressed }) => [
                            {
                                width: MESSAGE_FIELD_RESTING_HEIGHT,
                                height: MESSAGE_FIELD_RESTING_HEIGHT,
                                alignItems: "center",
                                justifyContent: "center",
                                borderRadius: radii.full,
                                backgroundColor: pressed
                                    ? tokens.popSurfaceHover
                                    : tokens.popNeutralFill,
                            },
                            focusRing(actionRing.keyboardFocused, tokens),
                        ]}
                    >
                        <IconPause size={18} color={tokens.popTextPrimary} />
                    </Pressable>
                ) : (
                    <Pressable
                        testID={resolvedSendTestID}
                        accessibilityRole="button"
                        accessibilityLabel={sendLabel}
                        accessibilityState={{ disabled: !sendEnabled, busy: sending }}
                        disabled={!sendEnabled}
                        onPress={handleSend}
                        onFocus={actionRing.focusHandlers.onFocus}
                        onBlur={actionRing.focusHandlers.onBlur}
                        onPressIn={actionRing.focusHandlers.onPointerDown}
                        style={({ pressed }) => [
                            {
                                width: MESSAGE_FIELD_RESTING_HEIGHT,
                                height: MESSAGE_FIELD_RESTING_HEIGHT,
                                alignItems: "center",
                                justifyContent: "center",
                                borderRadius: radii.full,
                                backgroundColor: sendAvailable
                                    ? pressed && !sending
                                        ? tokens.popAccentPressed
                                        : tokens.pophAccentInk
                                    : controlBackground(plane, mode, "rest"),
                            },
                            focusRing(actionRing.keyboardFocused, tokens),
                        ]}
                    >
                        {sending ? (
                            <ActivityIndicator
                                testID={`${resolvedSendTestID}-spinner`}
                                size="small"
                                color={
                                    sendAvailable ? tokens.popOnIdentity : tokens.popTextMuted
                                }
                            />
                        ) : (
                            <IconSend
                                size={18}
                                color={
                                    sendAvailable ? tokens.popOnIdentity : tokens.popTextMuted
                                }
                            />
                        )}
                    </Pressable>
                )}
            </View>
            <EmojiSheet
                visible={emojiOpen}
                onClose={closeEmoji}
                onClosed={handleEmojiClosed}
                onSelect={bar.insertEmoji}
                onDelete={bar.deleteEmoji}
            />
        </View>
    );
}
