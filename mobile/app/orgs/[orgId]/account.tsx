import { useLocalSearchParams } from "expo-router";
import { AccountScreen } from "../../../src/shell";

export default function AccountRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    return <AccountScreen orgId={raw ?? ""} />;
}
