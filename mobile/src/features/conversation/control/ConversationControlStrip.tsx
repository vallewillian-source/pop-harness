import { View } from "react-native";
import { useAgentAvatarSource } from "@console/api/agentAvatars";
import type { ConversationAbilities } from "@console/components/inbox/conversationData";
import { useI18n } from "../../../i18n";
import { IconUser } from "../../../icons";
import { radii, spacing, useTheme, type ThemeTokens } from "../../../theme";
import { agentRingColor } from "../../../theme/agentRing";
import { AppText, Avatar, Button, Surface, Tag, type TagTone } from "../../../ui";

export type ConversationOwner = "human" | "ai" | "queue" | "closed";

export type ConversationControlStripProps = {
    owner: ConversationOwner;
    agentName: string;
    actorName: string;
    departmentName: string;
    abilities: ConversationAbilities;
    busy: boolean;
    onTakeover: () => void;
    onHandback: () => void;
    orgId?: string;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
    memberLabel?: string | null;
    testID?: string;
};

type OwnerVisual = {
    dot: string;
    tagTone: TagTone;
    avatarName: string;
    showAvatar: boolean;
    badge: string;
    title: string;
    body: string;
};

function dotColor(tone: "success" | "info" | "attention" | "muted", tokens: ThemeTokens): string {
    switch (tone) {
        case "success":
            return tokens.popSuccess;
        case "info":
            return tokens.popInfoStrong;
        case "attention":
            return tokens.popAccent;
        case "muted":
            return tokens.popTextMuted;
    }
}

function tagTone(tone: "success" | "info" | "attention" | "muted"): TagTone {
    switch (tone) {
        case "success":
            return "success";
        case "info":
            return "info";
        case "attention":
            return "accent";
        case "muted":
            return "neutral";
    }
}

export function ConversationControlStrip({
    owner,
    agentName,
    actorName,
    departmentName,
    abilities,
    busy,
    onTakeover,
    onHandback,
    orgId = "",
    agentId = null,
    agentAvatarVersion = null,
    agentAvatarBorderColor = null,
    memberLabel = null,
    testID = "conversation-control-strip",
}: ConversationControlStripProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const noAssistant = agentId === null;
    const agentOwner = owner === "ai" || owner === "queue";
    const showAgentPhoto = agentOwner && !noAssistant;
    const agentAvatarUrl = useAgentAvatarSource(
        orgId,
        showAgentPhoto ? agentId : "",
        showAgentPhoto ? agentAvatarVersion : null,
    );
    const ringColor = agentOwner
        ? agentRingColor(tokens, agentAvatarBorderColor)
        : owner === "human"
          ? tokens.popIdentityMembers
          : undefined;
    const noAssistantLabel = memberLabel ?? translate("inbox.noAssistant");
    const agent =
        noAssistant
            ? noAssistantLabel
            : agentName.trim() === ""
              ? translate("inbox.ownerAiTag")
              : agentName.trim();
    const actor =
        actorName.trim() === "" ? translate("conversation.stripHumanTitle") : actorName.trim();
    const department =
        departmentName.trim() === "" ? translate("inbox.allDepartments") : departmentName.trim();

    const visuals: Record<ConversationOwner, OwnerVisual> = {
        human: {
            dot: dotColor("success", tokens),
            tagTone: tagTone("success"),
            avatarName: actor,
            showAvatar: true,
            badge: translate("conversation.stripHumanBadge"),
            title: translate("conversation.stripHumanTitle"),
            body: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripHumanBody", { agent }),
        },
        ai: {
            dot: dotColor("info", tokens),
            tagTone: tagTone("info"),
            avatarName: agent,
            showAvatar: !noAssistant,
            badge: noAssistant
                ? translate("inbox.ownerUnassigned")
                : translate("conversation.stripAiBadge"),
            title: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripAiTitle", { agent }),
            body: noAssistant ? "" : translate("conversation.stripAiBody"),
        },
        queue: {
            dot: dotColor("attention", tokens),
            tagTone: tagTone("attention"),
            avatarName: agent,
            showAvatar: !noAssistant,
            badge: translate("conversation.stripQueuedBadge"),
            title: translate("conversation.stripQueuedTitle"),
            body: noAssistant
                ? `${noAssistantLabel} · ${department}`
                : translate("conversation.stripQueuedBody", {
                      agent,
                      department,
                  }),
        },
        closed: {
            dot: dotColor("muted", tokens),
            tagTone: tagTone("muted"),
            avatarName: actor,
            showAvatar: false,
            badge: translate("inbox.ownerClosedTag"),
            title: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripClosedTitle"),
            body: "",
        },
    };

    const visual = visuals[owner];
    const takeoverLabel =
        owner === "queue"
            ? translate("conversation.stripQueuedAction")
            : translate("conversation.stripAiAction");
    const handbackLabel = translate("conversation.stripHumanAction");

    let action = null;
    if (owner === "human") {
        if (abilities.canHandback && !noAssistant) {
            action = (
                <Button
                    testID="conversation-control-handback"
                    variant="secondary"
                    size="sm"
                    loading={busy}
                    disabled={busy}
                    accessibilityLabel={handbackLabel}
                    onPress={onHandback}
                >
                    {handbackLabel}
                </Button>
            );
        }
    } else if (owner === "ai" || owner === "queue") {
        if (abilities.canTakeover) {
            action = (
                <Button
                    testID="conversation-control-takeover"
                    variant="primary"
                    size="sm"
                    icon={<IconUser size={12} />}
                    loading={busy}
                    disabled={busy}
                    accessibilityLabel={takeoverLabel}
                    onPress={onTakeover}
                >
                    {takeoverLabel}
                </Button>
            );
        }
    }

    return (
        <Surface
            testID={testID}
            tone="card"
            rounded="none"
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                paddingHorizontal: spacing.xl,
                paddingVertical: spacing.md,
                borderTopWidth: 1,
                borderBottomWidth: 1,
                borderColor: tokens.popLine,
            }}
        >
            <View
                testID="conversation-control-dot"
                style={{
                    width: 8,
                    height: 8,
                    borderRadius: radii.full,
                    backgroundColor: visual.dot,
                }}
            />
            {visual.showAvatar ? (
                <Avatar
                    testID="conversation-control-avatar"
                    name={visual.avatarName}
                    imageSource={
                        showAgentPhoto && agentAvatarUrl !== null
                            ? { uri: agentAvatarUrl }
                            : null
                    }
                    ringColor={ringColor}
                    size={28}
                />
            ) : null}
            <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                <AppText
                    testID="conversation-control-title"
                    variant="bodySm"
                    tone="primary"
                    numberOfLines={2}
                >
                    {visual.title}
                </AppText>
                {visual.body === "" ? null : (
                    <AppText
                        testID="conversation-control-body"
                        variant="bodySm"
                        tone="secondary"
                        numberOfLines={2}
                    >
                        {visual.body}
                    </AppText>
                )}
                <Tag
                    testID="conversation-control-badge"
                    tier="quiet"
                    tone={visual.tagTone}
                    style={{ marginTop: spacing.micro }}
                >
                    {visual.badge}
                </Tag>
            </View>
            {action}
        </Surface>
    );
}
