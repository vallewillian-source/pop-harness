import { View } from "react-native";
import type { InternalConversation } from "@console/api/internalChat";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    lastActivityAt,
    type InternalNames,
    type InternalPreview,
} from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { spacing } from "../../../theme";
import { Avatar, Badge, ListRow } from "../../../ui";
import { compactInternalStamp } from "./stamp";

export type InternalConversationRowProps = {
    conversation: InternalConversation;
    selfId: string | null;
    names: InternalNames;
    preview: InternalPreview | null;
    pending: boolean;
    unread: number;
    departmentName?: string;
    showDivider?: boolean;
    now: number;
    onPress: () => void;
};

function previewOf(
    preview: InternalPreview | null,
    group: boolean,
    names: InternalNames,
    pending: boolean,
    fallback: string,
    translate: ReturnType<typeof useI18n>["translate"],
): { author: string | null; text: string } {
    const text = preview?.text?.trim() ?? "";
    if (text !== "") {
        const author = preview?.author ?? null;
        const serverName = preview?.authorName?.trim() ?? "";
        const label =
            serverName !== "" ? serverName : author !== null ? actorLabel(author, names) : "";
        return { author: group && author !== null ? label : null, text };
    }
    return { author: null, text: pending ? translate("internal.newMessagePreview") : fallback };
}

export function InternalConversationRow({
    conversation,
    selfId,
    names,
    preview,
    pending,
    unread,
    departmentName,
    showDivider = false,
    now,
    onPress,
}: InternalConversationRowProps) {
    const { translate } = useI18n();
    const group = isGroup(conversation);
    const title = conversationTitle(
        conversation,
        names,
        selfId,
        translate("internal.groupFallback"),
    );
    const fallback = group
        ? translate("internal.groupMembers", { count: conversation.participants.length })
        : [translate("internal.directWith"), departmentName ?? ""]
              .filter((value) => value !== "")
              .join(" · ");
    const parts = previewOf(preview, group, names, pending, fallback, translate);
    const description =
        parts.author === null ? parts.text : `${parts.author}: ${parts.text}`;
    const at = lastActivityAt(conversation);
    const stamp = compactInternalStamp(at, now, translate);

    return (
        <ListRow
            testID={`internal-conversation-${conversation.id}`}
            title={title}
            description={description}
            meta={stamp}
            unread={unread > 0}
            showDivider={showDivider}
            leading={
                <View style={{ position: "relative" }}>
                    <Avatar name={title} size={40} />
                    {group ? (
                        <View style={{ position: "absolute", right: -6, bottom: -6 }}>
                            <Badge
                                count={conversation.participants.length}
                                max={9}
                                tone="neutral"
                                accessibilityLabel={translate("internal.groupMembers", {
                                    count: conversation.participants.length,
                                })}
                            />
                        </View>
                    ) : null}
                </View>
            }
            trailing={
                unread > 0 ? (
                    <Badge
                        testID={`internal-conversation-unread-${conversation.id}`}
                        count={unread}
                        tone="accent"
                        accessibilityLabel={translate("navigation.unreadCount", { count: unread })}
                    />
                ) : undefined
            }
            onPress={onPress}
        />
    );
}
