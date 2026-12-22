import { View } from "react-native";
import { radii, spacing } from "../../../theme";
import {
    AppText,
    Avatar,
    Button,
    Sheet,
    Tag,
    type AvatarImageSource,
    type TagTone,
} from "../../../ui";

export type ConversationControlSheetProps = {
    visible: boolean;
    onClose: () => void;
    sheetTitle: string;
    closeLabel: string;
    badge: string;
    badgeTone: TagTone;
    title: string;
    body: string;
    error: string | null;
    showAvatar: boolean;
    avatarName: string;
    avatarImageSource: AvatarImageSource | null;
    ringColor?: string;
    actionLabel: string | null;
    actionVariant?: "primary" | "secondary";
    actionTestID?: string;
    onAction?: () => void;
    busy: boolean;
    testID?: string;
};

export function ConversationControlSheet({
    visible,
    onClose,
    sheetTitle,
    closeLabel,
    badge,
    badgeTone,
    title,
    body,
    error,
    showAvatar,
    avatarName,
    avatarImageSource,
    ringColor,
    actionLabel,
    actionVariant = "primary",
    actionTestID = "conversation-control-sheet-action",
    onAction,
    busy,
    testID = "conversation-control-sheet",
}: ConversationControlSheetProps) {
    const hasAction = actionLabel !== null && onAction !== undefined;
    return (
        <Sheet
            visible={visible}
            onClose={onClose}
            title={sheetTitle}
            closeLabel={closeLabel}
            testID={testID}
            footer={
                hasAction ? (
                    <Button
                        testID={actionTestID}
                        variant={actionVariant}
                        size="md"
                        fullWidth
                        loading={busy}
                        disabled={busy}
                        accessibilityLabel={actionLabel}
                        onPress={onAction}
                    >
                        {actionLabel}
                    </Button>
                ) : undefined
            }
        >
            <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.lg }}>
                {showAvatar ? (
                    <Avatar
                        testID="conversation-control-avatar"
                        name={avatarName}
                        imageSource={avatarImageSource}
                        ringColor={ringColor}
                        size={40}
                    />
                ) : null}
                <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                    <Tag
                        testID="conversation-control-badge"
                        tier="quiet"
                        tone={badgeTone}
                        style={{ borderRadius: radii.chip }}
                    >
                        {badge}
                    </Tag>
                    <AppText
                        testID="conversation-control-sheet-title"
                        variant="titleMd"
                        tone="primary"
                    >
                        {title}
                    </AppText>
                </View>
            </View>
            {body === "" ? null : (
                <AppText testID="conversation-control-body" variant="bodyMd" tone="secondary">
                    {body}
                </AppText>
            )}
            {error === null ? null : (
                <View role="alert" accessibilityLiveRegion="assertive">
                    <AppText
                        testID="conversation-control-sheet-error"
                        variant="bodySm"
                        tone="danger"
                    >
                        {error}
                    </AppText>
                </View>
            )}
        </Sheet>
    );
}
