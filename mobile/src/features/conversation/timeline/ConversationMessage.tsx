import { useState } from "react";
import { Animated, useWindowDimensions, View } from "react-native";
import type { ConversationMessage as Message } from "@console/api/conversation";
import { useAgentAvatarSource } from "@console/api/agentAvatars";
import type { AvatarKind, MessageAvatarVersions } from "@console/api/avatars";
import { normalizeAvatarVersion } from "@console/api/avatars";
import {
    authorName,
    authorTagKey,
    messageReactions,
    messageSide,
    type MessageSide,
} from "@console/components/inbox/conversationData";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { translateUnsupportedText } from "@console/media/mediaText";
import type { MessageReply, ReplyFields } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { IconInfo } from "../../../icons";
import { MessageText } from "../../../markdown/MessageText";
import { fontFamilies, radii, spacing, useTheme } from "../../../theme";
import { agentRingColor } from "../../../theme/agentRing";
import { AppText, Avatar, Tag } from "../../../ui";
import {
    AttachmentList,
    IMAGE_MARGIN,
    isDisplayableImageAttachment,
    parseMessageAttachments,
} from "../attachments";
import { ReactionPill } from "../reactions";
import { ReplyQuote } from "../reply/ReplyQuote";
import { SwipeToReply } from "../reply/SwipeToReply";
import { formatTimelineTime } from "./timelineRows";

export type ReplyConversationMessage = Message & ReplyFields;

export type ConversationMessageItemProps = {
    message: ReplyConversationMessage;
    orgId: string;
    conversationId: string;
    clientName: string;
    agentName: string;
    actorName: string;
    channel: string | null;
    avatarVersions?: MessageAvatarVersions;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
    locale: string;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
    onReply?: (message: Message) => void;
    onOpenSheet?: (message: ReplyConversationMessage) => void;
    onQuotePress?: (reply: MessageReply) => void;
    highlighted?: boolean;
    highlightOpacity?: Animated.Value | number;
};

type HeadPhoto = {
    kind: AvatarKind;
    version: string;
};

export function ConversationMessageItem({
    message,
    orgId,
    conversationId,
    clientName,
    agentName,
    actorName,
    channel,
    avatarVersions,
    agentId,
    agentAvatarVersion,
    agentAvatarBorderColor,
    locale,
    currentMemberId = null,
    isOwnerPersonalLine = false,
    onReply,
    onOpenSheet,
    onQuotePress,
    highlighted = false,
    highlightOpacity = 1,
}: ConversationMessageItemProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const windowDimensions = useWindowDimensions();
    const side = messageSide(message);
    const fallback =
        side === "in"
            ? clientName
            : side === "agent"
              ? agentName
              : side === "system"
                ? ""
                : actorName;
    const name = authorName(message, fallback);
    const attachments = parseMessageAttachments(message.attachments);
    const rawText = message.text?.trim() ?? "";
    const localeValue = locale === "pt-BR" ? "pt-BR" : "en-US";
    const text =
        rawText === ""
            ? ""
            : (translateUnsupportedText(rawText, localeValue) ?? rawText);
    const dialect = channel === "whatsapp" && message.direction === "in" ? "whatsapp" : "markdown";
    const hasImages = attachments.some((attachment) =>
        isDisplayableImageAttachment(attachment),
    );
    const hasAttachments = attachments.length > 0;
    const [bubbleWidth, setBubbleWidth] = useState<number | null>(null);
    const fallbackColumnWidth = Math.max(0, windowDimensions.width - 2 * spacing.xl);
    const fallbackBubbleWidth =
        fallbackColumnWidth > 0 ? fallbackColumnWidth * 0.84 : null;
    const bubbleInnerWidth = bubbleWidth ?? fallbackBubbleWidth;
    let headPhoto: HeadPhoto | null = null;
    if (channel === "whatsapp" && side !== "system" && side !== "agent") {
        if (side === "in") {
            const version = normalizeAvatarVersion(avatarVersions?.contact);
            if (version !== null) headPhoto = { kind: "contact", version };
        } else if (message.origin === "device") {
            const version = normalizeAvatarVersion(avatarVersions?.account);
            if (version !== null) headPhoto = { kind: "account", version };
        }
    }
    const avatarUrl = useAvatarSource({
        orgId,
        conversationId,
        kind: headPhoto?.kind ?? "contact",
        version: headPhoto?.version ?? null,
    });
    const assistantPhoto = useAgentAvatarSource(
        orgId,
        side === "agent" && typeof agentId === "string" ? agentId : "",
        side === "agent" ? (agentAvatarVersion ?? null) : null,
    );
    const groups = messageReactions(message);
    const alignRight = side === "agent" || side === "human";
    const bubbleColor =
        side === "agent"
            ? tokens.popInfoSoft
            : side === "human"
              ? tokens.popSuccessSoft
              : tokens.popSurfaceCard;
    const showAvatar = side !== "agent" || (agentId !== null && agentId !== undefined);
    const ringColor =
        side === "agent"
            ? agentRingColor(tokens, agentAvatarBorderColor)
            : side === "human"
              ? tokens.popIdentityMembers
              : side === "in"
                ? tokens.popIdentityClients
                : undefined;
    const imageSource =
        side === "agent"
            ? assistantPhoto === null
                ? null
                : { uri: assistantPhoto }
            : avatarUrl === null
              ? null
              : { uri: avatarUrl };

    const reply = message.reply ?? null;
    const replyEnabled = message.can_reply === true && onReply !== undefined;
    const canCopy = rawText !== "";
    const sheetAvailable = onOpenSheet !== undefined && (replyEnabled || canCopy);
    const openSheet = sheetAvailable ? () => onOpenSheet?.(message) : undefined;

    return (
        <View
            testID={`conversation-message-${message.id}`}
            style={{
                width: "100%",
                flexDirection: "row",
                justifyContent: alignRight ? "flex-end" : "flex-start",
                position: "relative",
            }}
        >
            {highlighted ? (
                <Animated.View
                    testID={`conversation-message-highlight-${message.id}`}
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
                testID={`conversation-message-swipe-${message.id}`}
                enabled={replyEnabled}
                onReply={replyEnabled ? () => onReply?.(message) : undefined}
                onLongPress={openSheet}
                alignRight={alignRight}
            >
            <View
                testID={`conversation-message-container-${message.id}`}
                style={{
                    maxWidth: "84%",
                    minWidth: 0,
                    alignItems: alignRight ? "flex-end" : "flex-start",
                    gap: spacing.sm,
                    zIndex: 1,
                }}
            >
                <View
                    testID={`conversation-message-bubble-${message.id}`}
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
                                  if (width > 0 && (bubbleWidth === null || Math.abs(width - bubbleWidth) > 0.5)) {
                                      setBubbleWidth(width);
                                  }
                              }
                            : undefined
                    }
                    style={{
                        gap: hasImages ? 0 : spacing.sm,
                        paddingHorizontal: hasImages ? 0 : spacing.lg,
                        paddingVertical: hasImages ? 0 : spacing.md,
                        borderRadius: 12,
                        backgroundColor: bubbleColor,
                        maxWidth: "100%",
                        minWidth: 0,
                    }}
                >
                    <View
                        testID={`conversation-message-header-${message.id}`}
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
                        {showAvatar ? (
                            <Avatar
                                testID={`conversation-message-avatar-${message.id}`}
                                name={name === "" ? "?" : name}
                                imageSource={imageSource}
                                ringColor={ringColor}
                                size={24}
                            />
                        ) : null}
                        <AppText
                            testID={`conversation-message-author-${message.id}`}
                            variant="labelMd"
                            tone="primary"
                            numberOfLines={1}
                            style={{ flexShrink: 1, minWidth: 0 }}
                        >
                            {name === "" ? "—" : name}
                        </AppText>
                        <Tag
                            testID={`conversation-message-tag-${message.id}`}
                            tier="quiet"
                            tone={side === "agent" ? "info" : side === "human" ? "success" : "neutral"}
                            style={{ height: 18, paddingHorizontal: spacing.xs, alignItems: "center" }}
                        >
                            {translate(authorTagKey(side))}
                        </Tag>
                        <AppText
                            testID={`conversation-message-time-${message.id}`}
                            variant="monoBody"
                            tone="muted"
                            style={{
                                marginLeft: "auto",
                                fontSize: 10,
                                lineHeight: 14,
                                flexShrink: 0,
                            }}
                        >
                            {formatTimelineTime(locale, message.created_at)}
                        </AppText>
                    </View>
                    {reply === null ? null : (
                        <ReplyQuote
                            testID={`conversation-message-quote-${message.id}`}
                            reply={reply}
                            currentMemberId={currentMemberId}
                            isOwnerPersonalLine={isOwnerPersonalLine}
                            onPress={
                                onQuotePress === undefined ? undefined : () => onQuotePress(reply)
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
                            authorName={name === "" ? "—" : name}
                            timeLabel={formatTimelineTime(locale, message.created_at)}
                            caption={
                                text !== "" ? (
                                    <View testID={`conversation-message-text-${message.id}`}>
                                        <MessageText text={text} dialect={dialect} />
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
                                authorName={name === "" ? "—" : name}
                                timeLabel={formatTimelineTime(locale, message.created_at)}
                            />
                            {text === "" ? null : (
                                <View testID={`conversation-message-text-${message.id}`}>
                                    <MessageText text={text} dialect={dialect} />
                                </View>
                            )}
                        </>
                    )}
                    {reply?.delivery === "skipped" ? (
                        <View
                            testID={`conversation-message-quote-note-${message.id}`}
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: 5,
                            }}
                        >
                            <IconInfo size={12} color={tokens.popWarnText} />
                            <AppText
                                style={{
                                    color: tokens.popWarnText,
                                    fontSize: 11,
                                    lineHeight: 15,
                                }}
                            >
                                {translate("conversation.reply.notDelivered")}
                            </AppText>
                        </View>
                    ) : null}
                </View>
                {groups.length > 0 ? (
                    <ReactionPill
                        testID={`reaction-pill-${message.id}`}
                        groups={groups}
                        style={{ alignSelf: alignRight ? "flex-end" : "flex-start" }}
                    />
                ) : null}
            </View>
            </SwipeToReply>
        </View>
    );
}

export function SystemEventRow({
    message,
    locale,
}: {
    message: Message;
    locale: string;
}) {
    const { tokens, fontFamilies: fonts } = useTheme();
    const text = message.text?.trim() ?? "";
    if (text === "") return null;
    return (
        <View
            testID={`conversation-system-${message.id}`}
            role="separator"
            style={{
                width: "100%",
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
            <AppText
                variant="bodySm"
                tone="muted"
                align="center"
                style={{
                    flexShrink: 1,
                    maxWidth: "80%",
                    fontFamily: fonts.monoRegular,
                    fontSize: 11,
                    lineHeight: 15,
                }}
            >
                {text} · {formatTimelineTime(locale, message.created_at)}
            </AppText>
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
        </View>
    );
}

export type StreamingMessageRowProps = {
    orgId: string;
    agentName: string;
    tools: string[];
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
    locale: string;
};

export function StreamingMessageRow({
    orgId,
    agentName,
    tools,
    agentId,
    agentAvatarVersion,
    agentAvatarBorderColor,
    locale,
}: StreamingMessageRowProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const agentUrl = useAgentAvatarSource(
        orgId,
        typeof agentId === "string" ? agentId : "",
        agentId === null || agentId === undefined ? null : (agentAvatarVersion ?? null),
    );
    const ringColor = agentRingColor(tokens, agentAvatarBorderColor);
    return (
        <View
            testID="conversation-streaming"
            style={{
                width: "100%",
                flexDirection: "row",
                justifyContent: "flex-end",
            }}
        >
            <View
                style={{
                    maxWidth: "84%",
                    minWidth: 0,
                    gap: spacing.sm,
                    paddingHorizontal: spacing.lg,
                    paddingVertical: spacing.md,
                    borderRadius: 12,
                    backgroundColor: tokens.popInfoSoft,
                    opacity: 0.8,
                }}
                accessibilityState={{ busy: true }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                        minWidth: 0,
                        maxWidth: "100%",
                    }}
                >
                    {agentId === null ? null : (
                        <Avatar
                            testID="conversation-streaming-avatar"
                            name={agentName === "" ? "?" : agentName}
                            imageSource={agentUrl === null ? null : { uri: agentUrl }}
                            ringColor={ringColor}
                            size={24}
                        />
                    )}
                    <AppText variant="labelMd" tone="primary" numberOfLines={1} style={{ flexShrink: 1, minWidth: 0 }}>
                        {agentName === "" ? "—" : agentName}
                    </AppText>
                    <Tag tier="quiet" tone="info" style={{ height: 18, paddingHorizontal: spacing.xs }}>
                        {translate("conversation.authorAgentTag")}
                    </Tag>
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ marginLeft: "auto", fontSize: 10, lineHeight: 14 }}
                    >
                        {formatTimelineTime(locale, Date.now())}
                    </AppText>
                </View>
                {tools.map((tool, index) => (
                    <AppText
                        key={`${tool}-${index}`}
                        variant="bodySm"
                        tone="muted"
                        style={{ fontSize: 11, lineHeight: 16 }}
                    >
                        {translate("conversation.toolRunning", { name: tool })}
                    </AppText>
                ))}
                <View style={{ flexDirection: "row", alignItems: "center" }}>
                    <AppText variant="bodyMd" tone="secondary">
                        {translate("conversation.streamingLabel")}
                    </AppText>
                    <AppText
                        variant="bodyMd"
                        style={{ color: tokens.pophAccentInk, fontFamily: fontFamilies.sansBold }}
                    >
                        ▌
                    </AppText>
                </View>
            </View>
        </View>
    );
}
