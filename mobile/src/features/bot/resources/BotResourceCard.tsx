import { View } from "react-native";
import type { AssistantResource } from "@console/api/assistant";
import { useI18n } from "../../../i18n";
import { IconChevronRight } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import { AppText, Avatar, Card } from "../../../ui";

export type BotResourceCardProps = {
    resource: AssistantResource;
    onOpenConversation?: (conversationId: string) => void;
};

export function BotResourceCard({ resource, onOpenConversation }: BotResourceCardProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const testID = `bot-resource-${resource.kind}-${resource.ref}`;
    if (resource.kind !== "conversation") {
        return (
            <Card testID={testID} padding="lg">
                <AppText variant="bodyMd" tone="primary">
                    {resource.title}
                </AppText>
            </Card>
        );
    }
    return (
        <Card
            testID={testID}
            padding="lg"
            accessibilityLabel={translate("bot.openConversation", { title: resource.title })}
            accessibilityHint={resource.subtitle}
            onPress={() => onOpenConversation?.(resource.ref)}
        >
            <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.md }}>
                <Avatar name={resource.title} size={32} />
                <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                    <AppText variant="bodyMd" tone="primary" numberOfLines={1}>
                        {resource.title}
                    </AppText>
                    {resource.subtitle === undefined || resource.subtitle === "" ? null : (
                        <AppText variant="bodySm" tone="secondary" numberOfLines={1}>
                            {resource.subtitle}
                        </AppText>
                    )}
                </View>
                {resource.meta === undefined || resource.meta === "" ? null : (
                    <AppText
                        variant="bodySm"
                        style={{
                            color:
                                resource.urgent === true
                                    ? tokens.popWarnText
                                    : tokens.popTextMuted,
                        }}
                    >
                        {resource.meta}
                    </AppText>
                )}
                <IconChevronRight size={14} color={tokens.popTextMuted} />
            </View>
        </Card>
    );
}
