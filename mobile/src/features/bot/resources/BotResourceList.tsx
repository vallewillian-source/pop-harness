import { View } from "react-native";
import type { AssistantResource } from "@console/api/assistant";
import { spacing } from "../../../theme";
import { BotResourceCard } from "./BotResourceCard";

export type BotResourceListProps = {
    resources: AssistantResource[];
    onOpenConversation?: (conversationId: string) => void;
};

export function BotResourceList({ resources, onOpenConversation }: BotResourceListProps) {
    return (
        <View style={{ gap: spacing.md }}>
            {resources.map((resource) => (
                <BotResourceCard
                    key={`${resource.kind}:${resource.ref}`}
                    resource={resource}
                    onOpenConversation={onOpenConversation}
                />
            ))}
        </View>
    );
}
