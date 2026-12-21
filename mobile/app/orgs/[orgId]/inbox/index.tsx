import { useI18n } from "../../../../src/i18n";
import { EmptyState, Screen } from "../../../../src/ui";

export default function InboxPlaceholderScreen() {
    const { translate } = useI18n();
    return (
        <Screen title={translate("inbox.pageTitle")} testID="inbox-placeholder">
            <EmptyState title={translate("navigation.comingSoon")} />
        </Screen>
    );
}
