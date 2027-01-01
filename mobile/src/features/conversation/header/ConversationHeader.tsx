import type { ReactNode } from "react";
import { Pressable, View } from "react-native";
import type { InboxConversation } from "@console/api/inbox";
import { conversationContactAvatarVersion } from "@console/api/avatars";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../../i18n";
import { IconArrowLeft, IconInfo } from "../../../icons";
import { radii, sizes, spacing, useTheme } from "../../../theme";
import { AppText, Avatar, IconButton, Surface } from "../../../ui";
import { PersonalTag } from "../PersonalTag";
import { isPersonalConversation } from "../personalConversation";
import {
    conversationDisplayName,
    ownerStatusKey,
    type ConversationOwner,
} from "./conversationLabels";

export type ConversationHeaderChromeProps = {
    onBack: () => void;
    backLabel: string;
    backTestID?: string;
    testID?: string;
    children?: ReactNode;
};

export function ConversationHeaderChrome({
    onBack,
    backLabel,
    backTestID = "conversation-header-back",
    testID = "conversation-header",
    children,
}: ConversationHeaderChromeProps) {
    const { tokens } = useTheme();
    return (
        <Surface
            testID={testID}
            tone="panel"
            rounded="none"
            style={{
                flexDirection: "row",
                alignItems: "center",
                minHeight: sizes.topbarHeight,
                paddingHorizontal: spacing.xs,
                backgroundColor: tokens.popSurfacePanel,
            }}
        >
            <IconButton
                testID={backTestID}
                label={backLabel}
                variant="ghost"
                onPress={onBack}
            >
                <IconArrowLeft size={18} />
            </IconButton>
            {children}
        </Surface>
    );
}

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
    const avatarVersion = conversationContactAvatarVersion(conversation);
    const avatarUrl = useAvatarSource({
        orgId,
        conversationId: conversation.id,
        kind: "contact",
        version: avatarVersion,
    });
    const name = conversationDisplayName(conversation);
    const personal = isPersonalConversation(conversation);
    const statusLabel = translate(ownerStatusKey(owner));
    const detailsLabel = translate("conversation.rightTabDetails");

    return (
        <ConversationHeaderChrome
            onBack={onBack}
            backLabel={translate("conversation.backToInbox")}
        >
            <View
                style={{
                    flex: 1,
                    minWidth: 0,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                }}
            >
                <View style={{ alignItems: "center", gap: 2 }}>
                    <Avatar
                        testID="conversation-header-avatar"
                        name={name === "" ? "?" : name}
                        imageSource={avatarUrl === null ? null : { uri: avatarUrl }}
                        size={36}
                    />
                    {personal ? (
                        <PersonalTag testID="conversation-personal-tag" compact />
                    ) : null}
                </View>
                <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                    <AppText
                        testID="conversation-header-name"
                        variant="titleSm"
                        tone="primary"
                        numberOfLines={1}
                        ellipsizeMode="tail"
                        accessibilityRole="header"
                    >
                        {name === "" ? "—" : name}
                    </AppText>
                    <View
                        testID="conversation-header-meta"
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.xs,
                            minWidth: 0,
                        }}
                    >
                        {channelLabel === "" ? null : (
                            <>
                                <AppText
                                    testID="conversation-header-channel"
                                    variant="bodySm"
                                    tone="muted"
                                    numberOfLines={1}
                                    ellipsizeMode="tail"
                                    style={{ flexShrink: 1, minWidth: 0, lineHeight: 16 }}
                                >
                                    {channelLabel}
                                </AppText>
                                <AppText
                                    variant="bodySm"
                                    tone="muted"
                                    style={{ flexShrink: 0, lineHeight: 16 }}
                                >
                                    ·
                                </AppText>
                            </>
                        )}
                        <AppText
                            testID="conversation-header-status"
                            variant="bodySm"
                            tone="muted"
                            numberOfLines={1}
                            style={{ flexShrink: 0, lineHeight: 16 }}
                        >
                            {statusLabel}
                        </AppText>
                    </View>
                </View>
            </View>
            <Pressable
                testID="conversation-details-link"
                accessibilityRole="link"
                accessibilityLabel={detailsLabel}
                onPress={onOpenDetails}
                style={({ pressed }) => ({
                    width: sizes.minTapTarget,
                    height: sizes.minTapTarget,
                    minWidth: sizes.minTapTarget,
                    minHeight: sizes.minTapTarget,
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: radii.item,
                    backgroundColor: pressed ? tokens.popNeutralFillPressed : "transparent",
                })}
            >
                <IconInfo size={18} color={tokens.popTextSecondary} />
            </Pressable>
        </ConversationHeaderChrome>
    );
}
