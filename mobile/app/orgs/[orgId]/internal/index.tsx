import { View } from "react-native";
import { useLocalSearchParams } from "expo-router";
import { InternalInboxProvider } from "../../../../src/features/internal/InternalInboxProvider";
import { InternalListScreen } from "../../../../src/features/internal/list/InternalListScreen";

export default function InternalIndexRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    const orgId = raw ?? "";
    return (
        <View testID="internal-placeholder" style={{ flex: 1 }}>
            <InternalInboxProvider orgId={orgId}>
                <InternalListScreen />
            </InternalInboxProvider>
        </View>
    );
}
