import { useLocalSearchParams } from "expo-router";
import { BotThreadScreen } from "../../../../src/features/bot/thread/BotThreadScreen";

export default function BotThreadRoute() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        threadId?: string | string[];
    }>();
    const orgRaw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    const threadRaw = Array.isArray(params.threadId) ? params.threadId[0] : params.threadId;
    return <BotThreadScreen orgId={orgRaw ?? ""} threadId={threadRaw ?? ""} />;
}
