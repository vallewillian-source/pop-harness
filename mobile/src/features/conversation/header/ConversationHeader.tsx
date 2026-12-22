import { Pressable, View } from "react-native";
import type { InboxConversation } from "@console/api/inbox";
import { conversationContactAvatarVersion } from "@console/api/avatars";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../../i18n";
import { IconArrowLeft, IconInfo } from "../../../icons";
import { radii, spacing, sizes, useTheme } from "../../../theme";
import { AppText, Avatar, IconButton, Surface } from "../../../ui";
import { useKeyboardCompact } from "../../../ui/useKeyboardOpen";
import { AskBotSlot } from "./AskBotSlot";
import {
    conversationDisplayName,
    ownerStatusKey,
    type ConversationOwner,
} from "./conversationLabels";

export type ConversationHeaderProps = {
    orgId: string;
    conversation: InboxConversation;
    channelLabel: string;
    owner: ConversationOwner;
    onBack: () => void;
    onOpenDetails: () => void;
};

export function ConversationHeader({
    orgId,
    conversation,
    channelLabel,
    owner,
    onBack,
    onOpenDetails,
}: ConversationHeaderProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const compactKeyboard = useKeyboardCompact();
    const avatarVersion = conversationContactAvatarVersion(conversation);
    const avatarUrl = useAvatarSource({
        orgId,
        conversationId: conversation.id,
        kind: "contact",
        version: avatarVersion,
    });
    const name = conversationDisplayName(conversation);
    const statusLabel = translate(ownerStatusKey(owner));

    if (compactKeyboard) return null;

    return (
        <Surface
            testID="conversation-header"
            tone="card"
            rounded="none"
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                minHeight: 64,
                paddingHorizontal: spacing.lg,
                paddingVertical: spacing.md,
                borderBottomWidth: 1,
                borderBottomColor: tokens.popLine,
            }}
        >
            <IconButton
                testID="conversation-header-back"
                label={translate("conversation.backToInbox")}
                variant="ghost"
                onPress={onBack}
            >
                <IconArrowLeft size={18} />
            </IconButton>
            <Avatar
                testID="conversation-header-avatar"
                name={name === "" ? "?" : name}
                imageSource={avatarUrl === null ? null : { uri: avatarUrl }}
                size={36}
            />
            <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                <AppText
                    testID="conversation-header-name"
                    variant="titleMd"
                    tone="primary"
                    numberOfLines={1}
                    accessibilityRole="header"
                >
                    {name === "" ? "—" : name}
                </AppText>
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        flexWrap: "wrap",
                        gap: spacing.xs,
                    }}
                >
                    <AppText
                        testID="conversation-header-status"
                        variant="bodySm"
                        tone="muted"
                        numberOfLines={1}
                    >
                        {statusLabel}
                    </AppText>
                    {channelLabel === "" ? null : (
                        <>
                            <AppText variant="bodySm" tone="muted">
                                ·
                            </AppText>
                            <AppText
                                testID="conversation-header-channel"
                                variant="bodySm"
                                tone="muted"
                                numberOfLines={1}
                            >
                                {channelLabel}
                            </AppText>
                        </>
                    )}
                </View>
            </View>
            <AskBotSlot orgId={orgId} conversation={conversation} />
            <Pressable
                testID="conversation-details-link"
                accessibilityRole="link"
                accessibilityLabel={translate("conversation.rightTabDetails")}
                onPress={onOpenDetails}
                style={({ pressed }) => ({
                    minHeight: sizes.minTapTarget,
                    minWidth: sizes.minTapTarget,
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "center",
                    gap: spacing.xs,
                    paddingHorizontal: spacing.sm,
                    borderRadius: radii.item,
                    backgroundColor: pressed ? tokens.popNeutralFillPressed : "transparent",
                })}
            >
                <IconInfo size={16} color={tokens.popTextSecondary} />
                <AppText variant="labelMd" tone="secondary" numberOfLines={1}>
                    {translate("conversation.rightTabDetails")}
                </AppText>
            </Pressable>
        </Surface>
    );
}
