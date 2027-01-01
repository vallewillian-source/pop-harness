import { useState } from "react";
import { Pressable, View } from "react-native";
import { conversationContactAvatarVersion } from "@console/api/avatars";
import type { InboxConversation } from "@console/api/inbox";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import { IconBot, IconCheck, IconClock, IconUser } from "../../icons";
import { controlBackground, radii, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Badge, Tag, type TagTone } from "../../ui";
import { PersonalTag } from "../conversation/PersonalTag";
import { isPersonalConversation } from "../conversation/personalConversation";
import {
    channelKey,
    compactDuration,
    compactStamp,
    conversationName,
    conversationTimestamp,
    memberLineOwner,
    ownerKind,
    ownerWord,
    previewAuthor,
    waitingMinutes,
    type InboxOwnerKind,
    type OrgPerson,
} from "./inboxData";

export type ConversationRowProps = {
    orgId: string;
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    departmentName?: string;
    now: number;
    viaNumber?: string;
    people?: readonly OrgPerson[];
    memberLabel?: string;
    personal?: boolean;
    onPress?: (conversation: InboxConversation) => void;
};

function ownerTone(owner: InboxOwnerKind): TagTone {
    switch (owner) {
        case "ai":
            return "info";
        case "human-you":
            return "accent";
        case "queue":
            return "accent";
        case "human-other":
            return "neutral";
        case "closed":
            return "neutral";
    }
}

function OwnerBadge({ owner, testID }: { owner: InboxOwnerKind; testID: string }) {
    const { tokens, mode } = useTheme();
    if (owner === "queue") return null;
    const color =
        owner === "ai"
            ? tokens.popInfoStrong
            : owner === "human-you"
              ? tokens.pophAccentInk
              : owner === "closed"
                ? tokens.popTextMuted
                : tokens.popTextSecondary;
    return (
        <View
            testID={testID}
            style={{
                position: "absolute",
                right: -3,
                bottom: -3,
                width: 18,
                height: 18,
                alignItems: "center",
                justifyContent: "center",
                borderRadius: radii.full,
                backgroundColor: controlBackground("card", mode, "rest"),
            }}
        >
            {owner === "ai" ? (
                <IconBot size={10} color={color} />
            ) : owner === "closed" ? (
                <IconCheck size={10} color={color} />
            ) : (
                <IconUser size={10} color={color} />
            )}
        </View>
    );
}

export function ConversationRow({
    orgId,
    conversation,
    actorId,
    actorName,
    departmentName,
    now,
    viaNumber,
    people = [],
    memberLabel: memberLabelOverride,
    personal,
    onPress,
}: ConversationRowProps) {
    const { translate: t } = useI18n();
    const { tokens, mode, fontFamilies } = useTheme();
    const [hovered, setHovered] = useState(false);
    const avatarSrc = useAvatarSource({
        orgId: conversation.org_id || orgId,
        conversationId: conversation.id,
        kind: "contact",
        version: conversationContactAvatarVersion(conversation),
    });
    const owner = ownerKind(conversation, actorId);
    const personalConversation = personal ?? isPersonalConversation(conversation);
    const name = conversationName(conversation);
    const displayName = name === "" ? "—" : name;
    const at = conversationTimestamp(conversation);
    const unread = conversation.unread ?? 0;
    const channel = channelKey(conversation.channel);
    const channelName = channel === null ? conversation.channel : t(channel);
    const viaLine =
        viaNumber === undefined || viaNumber === ""
            ? ""
            : t("inbox.viaNumber", { phone: viaNumber });
    const noAssistant = conversation.agent_id === null;
    const memberOwner = memberLineOwner(conversation, people);
    const memberLabel =
        memberLabelOverride ??
        (memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name }));
    const noAssistantLabel = memberLabel ?? t("inbox.noAssistant");
    const preview = previewAuthor(conversation, actorName, t, noAssistantLabel);
    const agentName = noAssistant
        ? noAssistantLabel
        : conversation.agent?.name?.trim() ||
          conversation.agent_name?.trim() ||
          t("inbox.ownerAiFallback");
    const assigneeName =
        conversation.assignee?.name?.trim() ||
        (owner === "human-you" ? actorName.trim() : "");
    const closedBy =
        conversation.closed_by?.name?.trim() || conversation.closed_by_name?.trim() || "";
    const waiting = owner === "queue" ? waitingMinutes(conversation, now) : null;
    const ownerLine = ownerWord(
        owner,
        agentName,
        assigneeName,
        waiting,
        closedBy,
        noAssistant,
        noAssistantLabel,
        t,
    );
    const details = [ownerLine, channelName, viaLine, departmentName]
        .filter((value): value is string => value !== undefined && value !== "")
        .join(" · ");
    const previewText =
        preview.author === null ? preview.text : `${preview.author}: ${preview.text}`;
    const needsYou = owner === "queue" || owner === "human-you";
    const avatarSource = avatarSrc === null ? undefined : { uri: avatarSrc };
    const badgeOwner: InboxOwnerKind = owner === "ai" && noAssistant ? "queue" : owner;
    const badge = (
        <OwnerBadge owner={badgeOwner} testID={`conversation-owner-badge-${conversation.id}`} />
    );

    return (
        <Pressable
            testID={`conversation-row-${conversation.id}`}
            accessibilityRole="button"
            accessibilityLabel={t("inbox.openConversation", {
                name: name === "" ? "?" : name,
            })}
            accessibilityHint={details}
            onPress={() => onPress?.(conversation)}
            onHoverIn={() => setHovered(true)}
            onHoverOut={() => setHovered(false)}
            style={({ pressed }) => ({
                flexDirection: "row",
                alignItems: "flex-start",
                gap: spacing.lg,
                minHeight: 72,
                paddingVertical: spacing.lg,
                paddingHorizontal: spacing.lg,
                borderRadius: radii.card,
                backgroundColor:
                    pressed || hovered
                        ? controlBackground("card", mode, "active")
                        : unread > 0
                          ? tokens.popSurfaceHover
                          : tokens.popSurfaceCard,
            })}
        >
            <View style={{ alignItems: "center", gap: 2, marginTop: spacing.micro }}>
                <View style={{ position: "relative" }}>
                    <Avatar
                        testID={`conversation-avatar-${conversation.id}`}
                        name={displayName}
                        imageSource={avatarSource}
                        size={40}
                    />
                    {badge}
                </View>
                {personalConversation ? (
                    <PersonalTag
                        testID={`conversation-personal-${conversation.id}`}
                        compact
                    />
                ) : null}
            </View>
            <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
                    <AppText
                        testID={`conversation-name-${conversation.id}`}
                        variant="labelMd"
                        tone="primary"
                        numberOfLines={1}
                        style={{
                            flex: 1,
                            fontFamily:
                                unread > 0 ? fontFamilies.sansBold : fontFamilies.sansSemibold,
                        }}
                    >
                        {displayName}
                    </AppText>
                    {waiting !== null ? (
                        <View
                            testID={`conversation-waiting-${conversation.id}`}
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.micro,
                            }}
                        >
                            <IconClock size={11} color={tokens.popTextMuted} />
                            <AppText
                                variant="monoBody"
                                tone="muted"
                                style={{ fontSize: 10, lineHeight: 14 }}
                            >
                                {compactDuration(waiting, t)}
                            </AppText>
                        </View>
                    ) : (
                        <AppText
                            testID={`conversation-time-${conversation.id}`}
                            variant="monoBody"
                            tone="muted"
                            style={{ fontSize: 10, lineHeight: 14 }}
                        >
                            {compactStamp(at, now, t)}
                        </AppText>
                    )}
                </View>
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
                    <AppText
                        testID={`conversation-preview-${conversation.id}`}
                        variant="bodySm"
                        tone="secondary"
                        numberOfLines={1}
                        style={{ flex: 1 }}
                    >
                        {previewText}
                    </AppText>
                    {unread > 0 ? (
                        <Badge
                            testID={`conversation-unread-${conversation.id}`}
                            count={unread}
                            tone={needsYou ? "accent" : "neutral"}
                            accessibilityLabel={t("navigation.unreadCount", { count: unread })}
                        />
                    ) : null}
                </View>
                <View
                    style={{
                        flexDirection: "row",
                        flexWrap: "wrap",
                        alignItems: "center",
                        gap: spacing.xs,
                    }}
                >
                    <Tag
                        testID={`conversation-owner-${conversation.id}`}
                        tone={ownerTone(owner)}
                        tier="default"
                    >
                        {ownerLine}
                    </Tag>
                    {viaLine === "" ? null : (
                        <AppText
                            testID={`conversation-via-${conversation.id}`}
                            variant="bodySm"
                            tone="muted"
                        >
                            {viaLine}
                        </AppText>
                    )}
                    {departmentName === undefined || departmentName === "" ? null : (
                        <AppText
                            testID={`conversation-department-${conversation.id}`}
                            variant="bodySm"
                            tone="muted"
                        >
                            {departmentName}
                        </AppText>
                    )}
                    {memberLabel === null ? null : (
                        <AppText
                            testID={`conversation-member-${conversation.id}`}
                            variant="bodySm"
                            tone="muted"
                        >
                            {memberLabel}
                        </AppText>
                    )}
                    <AppText
                        testID={`conversation-channel-${conversation.id}`}
                        variant="bodySm"
                        tone="muted"
                    >
                        {channelName}
                    </AppText>
                </View>
            </View>
        </Pressable>
    );
}
