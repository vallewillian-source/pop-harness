import { useI18n } from "../../../../src/i18n";
import { EmptyState, Screen } from "../../../../src/ui";

export default function BotPlaceholderScreen() {
    const { translate } = useI18n();
    return (
        <Screen title={translate("assistant.headerTitle")} testID="bot-placeholder">
            <EmptyState title={translate("navigation.comingSoon")} />
        </Screen>
    );
}
