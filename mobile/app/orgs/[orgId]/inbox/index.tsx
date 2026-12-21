import { useLocalSearchParams } from "expo-router";
import { InboxListScreen } from "../../../../src/features/inbox";

export default function InboxRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    return <InboxListScreen orgId={raw ?? ""} />;
}
