import { View } from "react-native";
import { useLocalSearchParams } from "expo-router";
import { InternalInboxProvider } from "../../../../src/features/internal/InternalInboxProvider";
import { NewInternalConversationScreen } from "../../../../src/features/internal/new/NewInternalConversationScreen";

export default function InternalNewRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    const orgId = raw ?? "";
    return (
        <View testID="internal-new-route" style={{ flex: 1 }}>
            <InternalInboxProvider orgId={orgId}>
                <NewInternalConversationScreen />
            </InternalInboxProvider>
        </View>
    );
}
