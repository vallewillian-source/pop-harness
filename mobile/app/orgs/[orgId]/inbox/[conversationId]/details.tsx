import { useLocalSearchParams, useRouter } from "expo-router";
import { useI18n } from "../../../../../src/i18n";
import { EmptyState, Screen } from "../../../../../src/ui";

function paramValue(value: string | string[] | undefined): string {
    if (Array.isArray(value)) return value[0] ?? "";
    return value ?? "";
}

export default function ConversationDetailsPlaceholder() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        conversationId?: string | string[];
    }>();
    const router = useRouter();
    const { translate } = useI18n();
    const orgId = paramValue(params.orgId);
    const conversationId = paramValue(params.conversationId);

    const goBack = () => {
        if (router.canGoBack()) {
            router.back();
            return;
        }
        router.replace(
            `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
        );
    };

    return (
        <Screen
            testID="conversation-details-placeholder"
            title={translate("conversation.rightTabDetails")}
            onBack={goBack}
            backLabel={translate("conversation.backToConversation")}
        >
            <EmptyState title={translate("navigation.comingSoon")} />
        </Screen>
    );
}
