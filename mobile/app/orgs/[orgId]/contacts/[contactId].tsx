import { useLocalSearchParams, useRouter } from "expo-router";
import { ContactDetailsScreen } from "../../../../src/features/contacts/ContactDetailsScreen";
import { contactsPath } from "../../../../src/shell/routes";

function paramValue(value: string | string[] | undefined): string {
    if (Array.isArray(value)) return value[0] ?? "";
    return value ?? "";
}

export default function ContactDetailsRoute() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        contactId?: string | string[];
    }>();
    const router = useRouter();
    const orgId = paramValue(params.orgId);
    const contactId = paramValue(params.contactId);
    const goBack = () => {
        if (router.canGoBack()) {
            router.back();
            return;
        }
        router.replace(orgId === "" ? "/orgs" : contactsPath(orgId));
    };
    return (
        <ContactDetailsScreen orgId={orgId} contactId={contactId} onBack={goBack} />
    );
}
