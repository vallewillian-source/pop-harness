import { useLocalSearchParams } from "expo-router";
import { ContactListScreen } from "../../../../src/features/contacts/ContactListScreen";

export default function ContactsRoute() {
    const params = useLocalSearchParams<{ orgId?: string | string[] }>();
    const raw = Array.isArray(params.orgId) ? params.orgId[0] : params.orgId;
    return <ContactListScreen orgId={raw ?? ""} />;
}
