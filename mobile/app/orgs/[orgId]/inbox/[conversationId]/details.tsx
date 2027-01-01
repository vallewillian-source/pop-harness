import { useEffect } from "react";
import { useLocalSearchParams, usePathname, useRouter } from "expo-router";
import { useConversationDetail } from "@console/components/inbox/useConversation";
import { isPersonalConversation } from "../../../../../src/features/conversation/personalConversation";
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
    const pathname = usePathname();
    const orgId = paramValue(params.orgId);
    const conversationId = paramValue(params.conversationId);
    const insideInternalLine = pathname.includes("/internal/line/");

    const detail = useConversationDetail(orgId, conversationId);
    const conversation = detail.conversation;
    useEffect(() => {
        if (insideInternalLine || conversation === null) return;
        if (!isPersonalConversation(conversation)) return;
        router.replace(
            `/orgs/${encodeURIComponent(orgId)}/internal/line/${encodeURIComponent(conversation.id)}/details`,
        );
    }, [conversation, insideInternalLine, orgId, router]);

    const goBack = () => {
        if (router.canGoBack()) {
            router.back();
            return;
        }
        router.replace(
            insideInternalLine
                ? `/orgs/${encodeURIComponent(orgId)}/internal/line/${encodeURIComponent(conversationId)}`
                : `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
        );
    };

    return <DetailsScreen orgId={orgId} conversationId={conversationId} onBack={goBack} />;
}
