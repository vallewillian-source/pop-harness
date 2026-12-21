import { useLocalSearchParams } from "expo-router";
import { InternalInboxProvider } from "../../../../src/features/internal/InternalInboxProvider";
import { InternalThreadScreen } from "../../../../src/features/internal/thread/InternalThreadScreen";

export default function InternalThreadRoute() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        conversationId?: string | string[];
    }>();
    const rawOrg = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    const rawConversation = Array.isArray(params.conversationId)
        ? params.conversationId[0]
        : params.conversationId;
    const orgId = rawOrg ?? "";
    const conversationId = rawConversation ?? "";
    return (
        <InternalInboxProvider orgId={orgId} conversationId={conversationId}>
            <InternalThreadScreen />
        </InternalInboxProvider>
    );
}
