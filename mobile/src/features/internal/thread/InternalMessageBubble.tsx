import { useState } from "react";
import { Animated, useWindowDimensions, View } from "react-native";
import type { InternalMessage } from "@console/api/internalChat";
import { actorLabel, type InternalNames } from "@console/components/internal/internalData";
import type { MessageReply } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { IconRefresh } from "../../../icons";
import { MessageText } from "../../../markdown/MessageText";
import { controlBackground, radii, spacing, usePlane, useTheme } from "../../../theme";
import { AppText, Button, Tag } from "../../../ui";
import {
    AttachmentList,
    IMAGE_MARGIN,
    isDisplayableImageAttachment,
    parseMessageAttachments,
} from "../../conversation/attachments";
import { ReplyQuote } from "../../conversation/reply/ReplyQuote";
import { SwipeToReply } from "../../conversation/reply/SwipeToReply";
import { internalTime } from "../list/stamp";
import type { InternalOutgoingMessage } from "../InternalInboxProvider";

export type InternalMessageBubbleProps = {
    message: InternalMessage;
    own: boolean;
    names: InternalNames;
    locale: string;
    orgId: string;
    conversationId: string;
    selfId: string | null;
    onReply?: (message: InternalMessage) => void;
    onOpenSheet?: (message: InternalMessage) => void;
    onQuotePress?: (reply: MessageReply) => void;
    highlighted?: boolean;
    highlightOpacity?: Animated.Value | number;
};

export function InternalMessageBubble({
    message,
    own,
    names,
    locale,
    orgId,
    conversationId,
    selfId,
    onReply,
    onOpenSheet,
    onQuotePress,
    highlighted = false,
    highlightOpacity = 1,
}: InternalMessageBubbleProps) {
    const { translate } = useI18n();
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const windowDimensions = useWindowDimensions();
    const author =
        message.author_name?.trim() ||
        (message.author_id === null ? "?" : actorLabel(message.author_id, names));
    const attachments = parseMessageAttachments(message.attachments);
    const hasImages = attachments.some((attachment) =>
        isDisplayableImageAttachment(attachment),
    );
    const hasAttachments = attachments.length > 0;
    const text = message.text?.trim() ?? "";
    const [bubbleWidth, setBubbleWidth] = useState<number | null>(null);
    const fallbackColumnWidth = Math.max(0, windowDimensions.width - 2 * spacing.xl);
    const fallbackBubbleWidth =
        fallbackColumnWidth > 0 ? fallbackColumnWidth * 0.86 : null;
    const bubbleInnerWidth = bubbleWidth ?? fallbackBubbleWidth;
    const reply = message.reply ?? null;
    const replyEnabled = message.can_reply === true && onReply !== undefined;
    const canCopy = text !== "";
    const sheetAvailable = onOpenSheet !== undefined && (replyEnabled || canCopy);
    const openSheet = sheetAvailable ? () => onOpenSheet?.(message) : undefined;
    return (
        <View
            testID={`internal-message-row-${message.id}`}
            style={{
                width: "100%",
                flexDirection: "row",
                justifyContent: own ? "flex-end" : "flex-start",
                position: "relative",
            }}
        >
            {highlighted ? (
                <Animated.View
                    testID={`internal-message-highlight-${message.id}`}
                    pointerEvents="none"
                    style={{
                        position: "absolute",
                        top: -6,
                        bottom: -6,
                        left: -8,
                        right: -8,
                        borderRadius: radii.card,
                        backgroundColor: tokens.popAccentSoft,
                        opacity: highlightOpacity,
                    }}
                />
            ) : null}
            <SwipeToReply
                testID={`internal-message-swipe-${message.id}`}
                enabled={replyEnabled}
                onReply={replyEnabled ? () => onReply?.(message) : undefined}
                onLongPress={openSheet}
                alignRight={own}
            >
                <View
                    testID={`internal-message-container-${message.id}`}
                    style={{
                        maxWidth: "86%",
                        minWidth: 0,
                        alignItems: own ? "flex-end" : "flex-start",
                        zIndex: 1,
                    }}
                >
                    <View
                        testID={`internal-message-${message.id}`}
                        accessibilityActions={
                            replyEnabled
                                ? [{ name: "reply", label: translate("conversation.reply.action") }]
                                : undefined
                        }
                        onAccessibilityAction={
                            replyEnabled
                                ? (event) => {
                                      const actionName = (
                                          event.nativeEvent as { actionName?: string }
                                      ).actionName;
                                      if (actionName === "reply") onReply?.(message);
                                  }
                                : undefined
                        }
                        onLayout={
                            hasAttachments
                                ? (event) => {
                                      const width = event.nativeEvent.layout.width;
                                      if (
                                          width > 0 &&
                                          (bubbleWidth === null ||
                                              Math.abs(width - bubbleWidth) > 0.5)
                                      ) {
                                          setBubbleWidth(width);
                                      }
                                  }
                                : undefined
                        }
                        style={{
                            gap: hasImages ? 0 : spacing.xs,
                            paddingHorizontal: hasImages ? 0 : spacing.lg,
                            paddingVertical: hasImages ? 0 : spacing.md,
                            borderRadius: 12,
                            backgroundColor: own
                                ? tokens.popSuccessSoft
                                : controlBackground(plane, mode, "rest"),
                            maxWidth: "100%",
                            minWidth: 0,
                        }}
                    >
                        <View
                            testID={`internal-message-header-${message.id}`}
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.sm,
                                minWidth: 0,
                                maxWidth: "100%",
                                ...(hasImages
                                    ? {
                                          paddingHorizontal: spacing.lg,
                                          paddingTop: spacing.md,
                                          paddingBottom: spacing.sm,
                                      }
                                    : null),
                            }}
                        >
                            <AppText
                                variant="labelCaps"
                                tone={own ? "success" : "secondary"}
                                numberOfLines={1}
                                style={{ flexShrink: 1, minWidth: 0 }}
                            >
                                {author}
                            </AppText>
                            {own ? <Tag tier="quiet">{translate("internal.youTag")}</Tag> : null}
                            <AppText
                                variant="monoBody"
                                tone="muted"
                                style={{
                                    fontSize: 10,
                                    lineHeight: 12,
                                    marginLeft: "auto",
                                    flexShrink: 0,
                                }}
                            >
                                {internalTime(message.created_at, locale)}
                            </AppText>
                        </View>
                        {reply === null ? null : (
                            <ReplyQuote
                                testID={`internal-message-quote-${message.id}`}
                                reply={reply}
                                currentMemberId={selfId}
                                onPress={
                                    onQuotePress === undefined
                                        ? undefined
                                        : () => onQuotePress(reply)
                                }
                                style={
                                    hasImages
                                        ? {
                                              marginLeft: IMAGE_MARGIN,
                                              marginRight: IMAGE_MARGIN,
                                              marginBottom: spacing.sm - IMAGE_MARGIN,
                                          }
                                        : undefined
                                }
                            />
                        )}
                        {hasImages ? (
                            <AttachmentList
                                orgId={orgId}
                                conversationId={conversationId}
                                attachments={attachments}
                                innerWidth={bubbleInnerWidth}
                                fillImageWidth={bubbleWidth !== null}
                                authorName={author}
                                timeLabel={internalTime(message.created_at, locale)}
                                caption={
                                    text !== "" ? (
                                        <View testID={`internal-message-text-${message.id}`}>
                                            <MessageText text={text} />
                                        </View>
                                    ) : undefined
                                }
                            />
                        ) : (
                            <>
                                <AttachmentList
                                    orgId={orgId}
                                    conversationId={conversationId}
                                    attachments={attachments}
                                    innerWidth={bubbleInnerWidth}
                                    fillImageWidth={bubbleWidth !== null}
                                    authorName={author}
                                    timeLabel={internalTime(message.created_at, locale)}
                                />
                                {text === "" ? null : (
                                    <View testID={`internal-message-text-${message.id}`}>
                                        <MessageText text={text} />
                                    </View>
                                )}
                            </>
                        )}
                    </View>
                </View>
            </SwipeToReply>
        </View>
    );
}

export type InternalOutgoingBubbleProps = {
    item: InternalOutgoingMessage;
    locale: string;
    retry: (key: string) => void;
    selfId: string | null;
};

export function InternalOutgoingBubble({
    item,
    locale,
    retry,
    selfId,
}: InternalOutgoingBubbleProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const failed = item.status === "failed";
    const author = item.authorName.trim() === "" ? "?" : item.authorName;
    return (
        <View
            testID={`internal-outgoing-${item.key}`}
            style={{
                alignItems: "flex-end",
                opacity: item.status === "sending" ? 0.72 : 1,
            }}
        >
            <View
                style={{
                    maxWidth: "86%",
                    paddingVertical: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: failed ? tokens.popDangerSoft : tokens.popSuccessSoft,
                    gap: item.reply === null ? spacing.xs : spacing.sm,
                }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                    }}
                >
                    <AppText
                        variant="labelCaps"
                        tone={failed ? "danger" : "success"}
                        numberOfLines={1}
                        style={{ flexShrink: 1, minWidth: 0 }}
                    >
                        {author}
                    </AppText>
                    <Tag tier="quiet">{translate("internal.youTag")}</Tag>
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 10, lineHeight: 12, marginLeft: "auto" }}
                    >
                        {internalTime(item.createdAt, locale)}
                    </AppText>
                </View>
                {item.reply === null ? null : (
                    <ReplyQuote
                        testID={`internal-outgoing-quote-${item.key}`}
                        reply={item.reply}
                        currentMemberId={selfId}
                    />
                )}
                <MessageText text={item.text} />
                {item.status === "sending" ? (
                    <AppText variant="bodySm" tone="muted">
                        {translate("internal.sending")}
                    </AppText>
                ) : (
                    <View
                        style={{
                            flexDirection: "row",
                            justifyContent: "flex-end",
                            alignItems: "center",
                        }}
                    >
                        <Button
                            testID={`internal-outgoing-retry-${item.key}`}
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={14} />}
                            onPress={() => retry(item.key)}
                        >
                            {translate("internal.retry")}
                        </Button>
                    </View>
                )}
            </View>
        </View>
    );
}
