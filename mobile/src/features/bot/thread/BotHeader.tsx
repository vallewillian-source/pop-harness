import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { IconChevronLeft, IconPlus } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import { AppText, IconButton } from "../../../ui";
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
        <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.md }}>
            {onBack === undefined ? null : (
                <IconButton
                    testID="bot-back"
                    label={translate("assistant.history")}
                    variant="ghost"
                    onPress={onBack}
                >
                    <IconChevronLeft size={18} />
                </IconButton>
            )}
            <View
                style={{
                    flex: 1,
                    minWidth: 0,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                }}
            >
                <BotAvatar size={38} />
                <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                    <AppText
                        variant="titleMd"
                        tone="primary"
                        numberOfLines={1}
                        accessibilityRole="header"
                    >
                        {translate("assistant.headerTitle")}
                    </AppText>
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
                        <AppText variant="bodySm" tone="muted" numberOfLines={1}>
                            {translate("assistant.headerSubtitle")}
                        </AppText>
                    </View>
                </View>
            </View>
            {onNew === undefined ? null : (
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
            )}
        </View>
    );
}
