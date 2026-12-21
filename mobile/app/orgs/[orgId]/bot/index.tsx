import { useLocalSearchParams } from "expo-router";
import { View } from "react-native";
import { BotHistoryScreen } from "../../../../src/features/bot/history/BotHistoryScreen";

export default function BotHistoryRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    return (
        <View testID="bot-placeholder" style={{ flex: 1 }}>
            <BotHistoryScreen orgId={raw ?? ""} />
        </View>
    );
}
