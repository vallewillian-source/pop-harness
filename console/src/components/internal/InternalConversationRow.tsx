import { Link } from "react-router-dom";
import {
    SofaAvatar,
    SofaAvatarGroup,
    SofaCountChip,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { InternalConversation } from "../../api/internalChat";
import type { TranslationKey } from "../../i18n/catalog";
import { useI18n } from "../../i18n";
import { relativeStamp } from "../inbox/inboxData";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    lastActivityAt,
    participantIds,
    type InternalNames,
    type InternalPreview,
} from "./internalData";

export type InternalConversationRowProps = {
    conversation: InternalConversation;
    selfId: string | null;
    names: InternalNames;
    preview: InternalPreview | null;
    pending: boolean;
    unread: number;
    active: boolean;
    now: number;
};

export function InternalConversationRow({
    conversation,
    selfId,
    names,
    preview,
    pending,
    unread,
    active,
    now,
}: InternalConversationRowProps) {
    const { translate: t } = useI18n();
    const group = isGroup(conversation);
    const title = conversationTitle(conversation, names, selfId, t("internal.groupFallback"));
    const members = participantIds(conversation).map((actorId) => ({
        name: actorLabel(actorId, names),
        identity: "members" as const,
    }));
    const previewText = previewTextOf(preview, group, names, pending, t);
    const at = lastActivityAt(conversation);
    const to = `/orgs/${encodeURIComponent(conversation.org_id)}/inbox/internal/${encodeURIComponent(
        conversation.id,
    )}`;

    return (
        <Link
            to={to}
            className={`poph-internal-row${active ? " poph-internal-row--active" : ""}`}
            aria-current={active ? "page" : undefined}
            data-conversation-id={conversation.id}
        >
            {group ? (
                <SofaAvatarGroup
                    className="poph-internal-row__avatar"
                    members={members}
                    max={3}
                    size={24}
                    label={title}
                />
            ) : (
                <SofaAvatar
                    className="poph-internal-row__avatar"
                    name={title}
                    size={36}
                    identity="members"
                />
            )}
            <span className="poph-internal-row__body">
                <span className="poph-internal-row__top">
                    <span className="poph-internal-row__name" title={title}>
                        {title}
                    </span>
                    {group ? (
                        <SofaTag tier="quiet" className="poph-internal-row__tag">
                            {t("internal.groupBadge", { count: conversation.participants.length })}
                        </SofaTag>
                    ) : (
                        <SofaTag tier="quiet" className="poph-internal-row__tag">
                            {t("internal.directTag")}
                        </SofaTag>
                    )}
                    <span className="poph-internal-row__time">{relativeStamp(at, now, t)}</span>
                </span>
                <span className="poph-internal-row__previewline">
                    <span className="poph-internal-row__preview">{previewText}</span>
                    {unread > 0 && (
                        <SofaCountChip className="poph-internal-row__unread">
                            {unread > 99 ? "99+" : unread}
                        </SofaCountChip>
                    )}
                </span>
            </span>
        </Link>
    );
}

function previewTextOf(
    preview: InternalPreview | null,
    group: boolean,
    names: InternalNames,
    pending: boolean,
    t: (key: TranslationKey) => string,
): string {
    const text = preview?.text?.trim() ?? "";
    if (text !== "") {
        const author = preview?.author ?? null;
        if (group && author !== null) {
            return `${actorLabel(author, names)}: ${text}`;
        }
        return text;
    }
    return pending ? t("internal.newMessagePreview") : "";
}
