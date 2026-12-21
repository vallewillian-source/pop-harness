import { useLocalSearchParams, useRouter } from "expo-router";
import { DetailsScreen } from "../../../../../src/features/details";

function paramValue(value: string | string[] | undefined): string {
    if (Array.isArray(value)) return value[0] ?? "";
    return value ?? "";
}

export default function ConversationDetailsRoute() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        conversationId?: string | string[];
    }>();
    const router = useRouter();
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

    return <DetailsScreen orgId={orgId} conversationId={conversationId} onBack={goBack} />;
}
