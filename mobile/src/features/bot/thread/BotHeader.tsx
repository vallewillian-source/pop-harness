import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { IconPlus } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import { AppText, IconButton } from "../../../ui";
import { ConversationTopBar } from "../../thread/ConversationTopBar";
import { BotAvatar } from "./BotAvatar";

export type BotHeaderProps = {
    onBack?: () => void;
    onNew?: () => void;
    newBusy?: boolean;
    newTestID?: string;
};

export function BotHeader({
    onBack,
    onNew,
    newBusy = false,
    newTestID = "bot-thread-new",
}: BotHeaderProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <ConversationTopBar
            testID="bot-header"
            backLabel={translate("assistant.history")}
            backTestID="bot-back"
            onBack={onBack}
            leading={<BotAvatar size={36} />}
            title={translate("assistant.headerTitle")}
            titleTestID="bot-thread-title"
            secondary={
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.xs,
                    }}
                >
                    <View
                        style={{
                            width: 6,
                            height: 6,
                            borderRadius: 3,
                            backgroundColor: tokens.popSuccess,
                        }}
                    />
                    <AppText
                        testID="bot-header-subtitle"
                        variant="bodySm"
                        tone="muted"
                        numberOfLines={1}
                        style={{ flexShrink: 1, lineHeight: 16 }}
                    >
                        {translate("assistant.headerSubtitle")}
                    </AppText>
                </View>
            }
            trailing={
                onNew === undefined ? undefined : (
                    <IconButton
                        testID={newTestID}
                        label={translate("assistant.newConversation")}
                        variant="subtle"
                        loading={newBusy}
                        disabled={newBusy}
                        onPress={onNew}
                    >
                        <IconPlus size={18} />
                    </IconButton>
                )
            }
        />
    );
}
