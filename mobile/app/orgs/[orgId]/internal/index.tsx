import { useI18n } from "../../../../src/i18n";
import { EmptyState, Screen } from "../../../../src/ui";

export default function InternalPlaceholderScreen() {
    const { translate } = useI18n();
    return (
        <Screen title={translate("internal.pageTitle")} testID="internal-placeholder">
            <EmptyState title={translate("navigation.comingSoon")} />
        </Screen>
    );
}
