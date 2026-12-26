import { useCallback, useState } from "react";
import {
    ActivityIndicator,
    Pressable,
    View,
    useWindowDimensions,
    type LayoutChangeEvent,
} from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import {
    audioPlayerActionLabel,
    audioPlayerPositionLabel,
    audioPlayerStateLabel,
    formatDurationMs,
    mediaBadgeLabel,
    mediaKindLabel,
    transcriptStateLabel,
} from "@console/media/mediaText";
import { useI18n } from "../../../i18n";
import { IconAlertCircle, IconAudio, IconMic, IconPause, IconPlay } from "../../../icons";
import { controlBackground, radii, spacing, useTheme } from "../../../theme";
import { AppText } from "../../../ui";
import { focusRing, useFocusRing } from "../../../ui/focus";
import { useSwipeBlock } from "../reply/SwipeToReply";
import { downloadAttachmentSource } from "./attachmentSource";
import { useAudioEngine } from "./audioPlayer";
import { attachmentTranscriptState, attachmentTranscriptText } from "./types";

export const AUDIO_PLAYER_HEIGHT = 56;
export const AUDIO_PLAYER_MAX_WIDTH = 320;
export const AUDIO_PLAY_BUTTON_SIZE = 44;
export const AUDIO_PROGRESS_HEIGHT = 4;
export const AUDIO_PROGRESS_TOUCH_HEIGHT = 44;
export const TRANSCRIPT_COLLAPSE_LINES = 6;

export type AudioAttachmentProps = {
    orgId: string;
    conversationId: string;
    attachment: ConversationAttachment;
    innerWidth?: number | null;
};

type PressEvent = {
    nativeEvent: {
        locationX: number;
    };
};

function resolvedWidth(
    innerWidth: number | null | undefined,
    windowWidth: number,
): number {
    if (typeof innerWidth === "number" && Number.isFinite(innerWidth) && innerWidth > 0) {
        return Math.min(AUDIO_PLAYER_MAX_WIDTH, Math.max(1, Math.floor(innerWidth)));
    }
    const fallback = (windowWidth - 2 * spacing.xl) * 0.84 - 2 * spacing.lg;
    return Math.max(120, Math.min(AUDIO_PLAYER_MAX_WIDTH, Math.floor(fallback)));
}

export function transcriptVisualLineCount(
    text: string,
    width: number,
    fontScale = 1,
): number {
    const safeWidth = Math.max(1, width - 4);
    const scale = Number.isFinite(fontScale) && fontScale > 0 ? fontScale : 1;
    const perLine = Math.max(16, Math.floor(safeWidth / (6.4 * Math.max(1, scale))));
    let lines = 0;
    for (const line of text.split("\n")) {
        lines += Math.max(1, Math.ceil(line.length / perLine));
    }
    return lines;
}

export function AudioAttachment({
    orgId,
    conversationId,
    attachment,
    innerWidth,
}: AudioAttachmentProps) {
    const { translate, locale } = useI18n();
    const { tokens, mode } = useTheme();
    const viewport = useWindowDimensions();
    const width = resolvedWidth(innerWidth, viewport.width);
    const [expanded, setExpanded] = useState(false);
    const [progressWidth, setProgressWidth] = useState(0);
    const [downloading, setDownloading] = useState(false);
    const swipeBlock = useSwipeBlock();
    const toggleFocus = useFocusRing();
    const progressFocus = useFocusRing();
    const actionFocus = useFocusRing();
    const transcriptFocus = useFocusRing();
    const engine = useAudioEngine({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        name: attachment.name ?? "",
        mime: attachment.mime,
        durationMs: attachment.durationMs ?? null,
    });
    const declaredDuration =
        typeof attachment.durationMs === "number" &&
        Number.isFinite(attachment.durationMs) &&
        attachment.durationMs > 0
            ? Math.round(attachment.durationMs)
            : 0;
    const totalMs = engine.durationMs > 0 ? engine.durationMs : declaredDuration;
    const currentMs =
        totalMs > 0
            ? Math.min(Math.max(0, engine.positionMs), totalMs)
            : Math.max(0, engine.positionMs);
    const ratio = totalMs > 0 ? Math.min(1, Math.max(0, currentMs / totalMs)) : 0;
    const percentage = Math.round(ratio * 100);
    const positionLabel =
        totalMs > 0
            ? audioPlayerPositionLabel(currentMs, totalMs, locale)
            : formatDurationMs(currentMs) || formatDurationMs(0);
    const stateLabel = audioPlayerStateLabel(engine.status, locale);
    const voice = attachment.voice === true;
    const kindLabel = voice
        ? mediaBadgeLabel("voice", locale)
        : mediaKindLabel("audio", locale);
    const forwardedLabel =
        attachment.forwarded === true ? mediaBadgeLabel("forwarded", locale) : "";
    const attachmentLabel =
        forwardedLabel === "" ? kindLabel : `${kindLabel} · ${forwardedLabel}`;
    const busy = engine.status === "loading" || engine.status === "downloading";
    const failed = engine.status === "error" || engine.status === "unsupported";
    const playLabel =
        engine.status === "playing"
            ? audioPlayerActionLabel("pause", locale)
            : audioPlayerActionLabel("play", locale);
    const transcriptState = attachmentTranscriptState(attachment);
    const transcriptText = attachmentTranscriptText(attachment);
    const needsCollapse =
        transcriptText !== null &&
        transcriptVisualLineCount(transcriptText, width, viewport.fontScale) >
            TRANSCRIPT_COLLAPSE_LINES;

    const download = useCallback(async () => {
        if (downloading) return;
        setDownloading(true);
        try {
            await downloadAttachmentSource({
                orgId,
                conversationId,
                attachmentId: attachment.id,
                name: attachment.name ?? translate("conversation.attachmentName"),
                source: { status: "idle", url: null },
            });
        } catch {
            return;
        } finally {
            setDownloading(false);
        }
    }, [attachment.id, attachment.name, conversationId, downloading, orgId, translate]);

    const seekAt = (event: PressEvent) => {
        if (totalMs <= 0 || progressWidth <= 0) return;
        const ratioAtPoint = Math.min(
            1,
            Math.max(0, event.nativeEvent.locationX / progressWidth),
        );
        engine.seek(Math.round(ratioAtPoint * totalMs));
    };

    const onProgressLayout = (event: LayoutChangeEvent) => {
        const next = event.nativeEvent.layout.width;
        if (next > 0 && Math.abs(next - progressWidth) > 0.5) setProgressWidth(next);
    };

    const stepBy = (direction: "increment" | "decrement") => {
        const step = totalMs > 0 ? Math.max(1000, Math.round(totalMs * 0.1)) : 1000;
        const delta = direction === "increment" ? step : -step;
        engine.seek(Math.min(totalMs, Math.max(0, currentMs + delta)));
    };

    const actionLabel =
        engine.status === "unsupported"
            ? audioPlayerActionLabel("download", locale)
            : audioPlayerActionLabel("retry", locale);

    const transcript =
        transcriptState === "ok" && transcriptText !== null ? (
            <View
                testID={`attachment-transcript-${attachment.id}`}
                style={{ width, maxWidth: AUDIO_PLAYER_MAX_WIDTH, minWidth: 0, gap: spacing.xs }}
            >
                <AppText
                    testID={`audio-transcript-label-${attachment.id}`}
                    variant="labelCaps"
                    tone="muted"
                >
                    {transcriptStateLabel("ok", locale)}
                </AppText>
                <AppText
                    testID={`audio-transcript-text-${attachment.id}`}
                    variant="bodySm"
                    tone="secondary"
                    selectable
                    numberOfLines={
                        needsCollapse && !expanded ? TRANSCRIPT_COLLAPSE_LINES : undefined
                    }
                >
                    {transcriptText}
                </AppText>
                {needsCollapse ? (
                    <Pressable
                        testID={`audio-transcript-toggle-${attachment.id}`}
                        accessibilityRole="button"
                        accessibilityLabel={translate(
                            expanded
                                ? "conversation.media.transcription.showLess"
                                : "conversation.media.transcription.showMore",
                        )}
                        onPress={() => setExpanded((value) => !value)}
                        {...transcriptFocus.focusHandlers}
                        style={({ pressed }) => [
                            {
                                minHeight: 44,
                                minWidth: 44,
                                alignSelf: "flex-start",
                                justifyContent: "center",
                                paddingHorizontal: spacing.xs,
                                borderRadius: radii.button,
                                backgroundColor: pressed
                                    ? controlBackground("card", mode, "active")
                                    : "transparent",
                            },
                            focusRing(transcriptFocus.keyboardFocused, tokens),
                        ]}
                    >
                        <AppText variant="labelMd" tone="secondary">
                            {translate(
                                expanded
                                    ? "conversation.media.transcription.showLess"
                                    : "conversation.media.transcription.showMore",
                            )}
                        </AppText>
                    </Pressable>
                ) : null}
            </View>
        ) : (
            <View
                testID={`attachment-transcript-${attachment.id}`}
                style={{ width, maxWidth: AUDIO_PLAYER_MAX_WIDTH, minWidth: 0 }}
            >
                <AppText
                    testID={`audio-transcript-status-${attachment.id}`}
                    variant="bodySm"
                    tone="muted"
                >
                    {transcriptStateLabel(transcriptState, locale)}
                </AppText>
            </View>
        );

    return (
        <View
            testID={`attachment-audio-section-${attachment.id}`}
            onTouchStart={() => swipeBlock?.block()}
            onTouchEnd={() => swipeBlock?.unblock()}
            onTouchCancel={() => swipeBlock?.unblock()}
            style={{
                width,
                maxWidth: AUDIO_PLAYER_MAX_WIDTH,
                minWidth: 0,
                gap: spacing.xs,
            }}
        >
            <View
                testID={`attachment-audio-${attachment.id}`}
                accessibilityLabel={`${attachmentLabel}, ${stateLabel}`}
                style={{
                    width,
                    maxWidth: AUDIO_PLAYER_MAX_WIDTH,
                    minWidth: 0,
                    height: AUDIO_PLAYER_HEIGHT,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.sm,
                    paddingHorizontal: spacing.md,
                    borderRadius: radii.item,
                    backgroundColor: controlBackground("card", mode, "rest"),
                }}
            >
                {failed ? (
                    <>
                        <IconAlertCircle
                            size={16}
                            color={engine.status === "unsupported" ? tokens.popTextMuted : tokens.popDanger}
                        />
                        <View style={{ flex: 1, minWidth: 0 }}>
                            <AppText
                                testID={`audio-state-${attachment.id}`}
                                variant="bodySm"
                                tone={engine.status === "unsupported" ? "secondary" : "danger"}
                                numberOfLines={2}
                                maxFontSizeMultiplier={1.3}
                                style={{ fontSize: 11, lineHeight: 14 }}
                            >
                                {stateLabel}
                            </AppText>
                        </View>
                        <Pressable
                            testID={
                                engine.status === "unsupported"
                                    ? `audio-download-${attachment.id}`
                                    : `audio-retry-${attachment.id}`
                            }
                            accessibilityRole="button"
                            accessibilityLabel={actionLabel}
                            accessibilityState={{
                                busy: engine.status === "unsupported" && downloading,
                            }}
                            disabled={engine.status === "unsupported" && downloading}
                            onPress={
                                engine.status === "unsupported"
                                    ? () => void download()
                                    : engine.retry
                            }
                            {...actionFocus.focusHandlers}
                            style={({ pressed }) => [
                                {
                                    minHeight: 44,
                                    minWidth: 44,
                                    flexShrink: 0,
                                    paddingHorizontal: spacing.sm,
                                    alignItems: "center",
                                    justifyContent: "center",
                                    borderRadius: radii.button,
                                    backgroundColor: pressed
                                        ? tokens.popNeutralFillHover
                                        : controlBackground("card", mode, "active"),
                                },
                                focusRing(actionFocus.keyboardFocused, tokens),
                            ]}
                        >
                            {engine.status === "unsupported" && downloading ? (
                                <ActivityIndicator size="small" color={tokens.popTextPrimary} />
                            ) : (
                                <AppText
                                    variant="labelMd"
                                    tone="primary"
                                    numberOfLines={1}
                                    maxFontSizeMultiplier={1.3}
                                    style={{ fontSize: 12, lineHeight: 14 }}
                                >
                                    {actionLabel}
                                </AppText>
                            )}
                        </Pressable>
                    </>
                ) : (
                    <>
                        <Pressable
                            testID={`audio-toggle-${attachment.id}`}
                            accessibilityRole="button"
                            accessibilityLabel={playLabel}
                            accessibilityState={{ busy }}
                            onPress={engine.toggle}
                            {...toggleFocus.focusHandlers}
                            style={({ pressed }) => [
                                {
                                    width: AUDIO_PLAY_BUTTON_SIZE,
                                    height: AUDIO_PLAY_BUTTON_SIZE,
                                    borderRadius: radii.full,
                                    alignItems: "center",
                                    justifyContent: "center",
                                    backgroundColor: pressed
                                        ? tokens.popAccentPressed
                                        : tokens.popAccent,
                                },
                                focusRing(toggleFocus.keyboardFocused, tokens),
                            ]}
                        >
                            {busy ? (
                                <ActivityIndicator size="small" color={tokens.popAccentText} />
                            ) : engine.status === "playing" ? (
                                <IconPause size={20} color={tokens.popAccentText} />
                            ) : (
                                <IconPlay size={20} color={tokens.popAccentText} />
                            )}
                        </Pressable>
                        <View
                            style={{
                                flex: 1,
                                minWidth: 0,
                                height: AUDIO_PLAYER_HEIGHT,
                                justifyContent: "center",
                                gap: spacing.micro,
                            }}
                        >
                            <View
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.xs,
                                    height: 16,
                                    minWidth: 0,
                                }}
                            >
                                <View
                                    testID={`audio-icon-${voice ? "voice" : "audio"}-${attachment.id}`}
                                    accessibilityLabel={attachmentLabel}
                                >
                                    {voice ? (
                                        <IconMic size={13} color={tokens.popTextMuted} />
                                    ) : (
                                        <IconAudio size={13} color={tokens.popTextMuted} />
                                    )}
                                </View>
                                <AppText
                                    testID={`audio-state-${attachment.id}`}
                                    variant="bodySm"
                                    tone="secondary"
                                    numberOfLines={1}
                                    maxFontSizeMultiplier={1.3}
                                    style={{ flexShrink: 1, fontSize: 11, lineHeight: 14 }}
                                >
                                    {stateLabel}
                                </AppText>
                                <AppText
                                    testID={`audio-time-${attachment.id}`}
                                    variant="monoBody"
                                    tone="muted"
                                    numberOfLines={1}
                                    maxFontSizeMultiplier={1.3}
                                    style={{
                                        marginLeft: "auto",
                                        flexShrink: 0,
                                        fontSize: 10,
                                        lineHeight: 14,
                                    }}
                                >
                                    {positionLabel}
                                </AppText>
                            </View>
                            <Pressable
                                testID={`audio-progress-${attachment.id}`}
                                accessibilityRole="adjustable"
                                accessibilityLabel={translate("conversation.media.player.seek")}
                                accessibilityValue={{
                                    min: 0,
                                    max: totalMs,
                                    now: currentMs,
                                    text: positionLabel,
                                }}
                                accessibilityActions={[
                                    { name: "increment" },
                                    { name: "decrement" },
                                ]}
                                onAccessibilityAction={(event) => {
                                    const action = event.nativeEvent.actionName;
                                    if (action === "increment" || action === "decrement") {
                                        stepBy(action);
                                    }
                                }}
                                onPress={seekAt}
                                onLayout={onProgressLayout}
                                hitSlop={{ top: 2, bottom: 2, left: 0, right: 0 }}
                                {...progressFocus.focusHandlers}
                                style={({ pressed }) => [
                                    {
                                        height: 40,
                                        alignSelf: "stretch",
                                        justifyContent: "center",
                                        borderRadius: radii.chip,
                                        opacity: pressed ? 0.9 : 1,
                                    },
                                    focusRing(progressFocus.keyboardFocused, tokens),
                                ]}
                            >
                                <View
                                    testID={`audio-progress-track-${attachment.id}`}
                                    style={{
                                        height: AUDIO_PROGRESS_HEIGHT,
                                        borderRadius: radii.chip,
                                        backgroundColor: tokens.popLine,
                                        overflow: "hidden",
                                    }}
                                >
                                    <View
                                        testID={`audio-progress-fill-${attachment.id}`}
                                        style={{
                                            height: AUDIO_PROGRESS_HEIGHT,
                                            width: `${percentage}%`,
                                            backgroundColor: tokens.popAccent,
                                        }}
                                    />
                                </View>
                            </Pressable>
                        </View>
                    </>
                )}
            </View>
            {transcript}
        </View>
    );
}
