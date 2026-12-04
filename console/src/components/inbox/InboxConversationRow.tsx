import { Link } from "react-router-dom";
import { SofaAvatar, SofaCountChip } from "@sofacoding/sofa-ui";
import type { InboxConversation } from "../../api/inbox";
import { useI18n } from "../../i18n";
import {
    channelKey,
    conversationName,
    ownerKind,
    relativeStamp,
    type InboxOwnerKind,
} from "./inboxData";

const OWNER_CLASS: Record<InboxOwnerKind, string> = {
    "human-you": "human",
    "human-other": "human",
    ai: "ai",
    queue: "queue",
    closed: "closed",
};

export type InboxConversationRowProps = {
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    departmentName?: string;
    now: number;
};

export function InboxConversationRow({
    conversation,
    actorId,
    actorName,
    departmentName,
    now,
}: InboxConversationRowProps) {
    const { translate: t } = useI18n();
    const owner = ownerKind(conversation, actorId);
    const name = conversationName(conversation);
    const at = conversation.last_message_at ?? conversation.updated_at;
    const unread = conversation.unread ?? 0;
    const attention = owner === "queue" || owner === "human-you";
    const preview =
        conversation.summary?.trim() === undefined || conversation.summary?.trim() === ""
            ? t("inbox.noPreview")
            : (conversation.summary?.trim() ?? "");
    const channel = channelKey(conversation.channel);
    const meta = [channel === null ? conversation.channel : t(channel), departmentName]
        .filter((value): value is string => value !== undefined && value !== "")
        .join(" · ");
    const ownerLabel = ownerLabelFor(owner, conversation, actorName, t);
    const to = `/orgs/${encodeURIComponent(conversation.org_id)}/inbox/${encodeURIComponent(
        conversation.id,
    )}`;

    return (
        <Link
            to={to}
            className={`poph-inbox-card poph-inbox-card--${OWNER_CLASS[owner]}`}
            aria-label={t("inbox.openConversation", { name: name === "" ? "?" : name })}
            data-conversation-id={conversation.id}
        >
            <SofaAvatar
                name={name === "" ? "?" : name}
                size={34}
                identity="clients"
                className="poph-inbox-card__avatar"
            />
            <span className="poph-inbox-card__body">
                <span className="poph-inbox-card__top">
                    <span className="poph-inbox-card__name">{name === "" ? "—" : name}</span>
                    <span className="poph-inbox-card__time">{relativeStamp(at, now, t)}</span>
                </span>
                <span className="poph-inbox-card__previewline">
                    <span className="poph-inbox-card__preview">{preview}</span>
                    {unread > 0 && (
                        <SofaCountChip
                            className={
                                attention
                                    ? "poph-inbox-card__unread poph-inbox-card__unread--attention"
                                    : "poph-inbox-card__unread"
                            }
                        >
                            {unread}
                        </SofaCountChip>
                    )}
                </span>
                <span className="poph-inbox-card__bottom">
                    <span className={`poph-inbox-owner poph-inbox-owner--${OWNER_CLASS[owner]}`}>
                        <span className="poph-inbox-owner__dot" aria-hidden="true" />
                        {ownerLabel}
                    </span>
                    {meta !== "" && <span className="poph-inbox-card__meta">{meta}</span>}
                </span>
            </span>
        </Link>
    );
}

type Translate = ReturnType<typeof useI18n>["translate"];

function ownerLabelFor(
    owner: InboxOwnerKind,
    conversation: InboxConversation,
    actorName: string,
    t: Translate,
): string {
    switch (owner) {
        case "human-you":
            return actorName.trim() === ""
                ? t("inbox.ownerHumanYouTag")
                : t("inbox.ownerHumanYouNamed", { name: actorName.trim() });
        case "human-other":
            return t("inbox.ownerHumanOtherTag");
        case "ai": {
            const agent = conversation.agent_name?.trim() ?? "";
            return agent === "" ? t("inbox.ownerAiTag") : t("inbox.ownerAiNamed", { name: agent });
        }
        case "queue":
            return t("inbox.ownerQueueTag");
        case "closed":
            return t("inbox.ownerClosedTag");
    }
}
