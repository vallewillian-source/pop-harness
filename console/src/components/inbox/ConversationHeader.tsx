import { Link } from "react-router-dom";
import { IconArrowLeft, SofaAvatar, SofaButton } from "@sofacoding/sofa-ui";
import type { InboxConversation } from "../../api/inbox";
import { useI18n } from "../../i18n";
import { conversationName } from "./inboxData";
import type { ConversationAbilities } from "./conversationData";

export type ConversationHeaderProps = {
    conversation: InboxConversation;
    channelLabel: string;
    departmentName: string;
    abilities: ConversationAbilities;
    busy: boolean;
    onAssign: () => void;
    onClose: () => void;
    onMarkRead: () => void;
};

export function ConversationHeader({
    conversation,
    channelLabel,
    departmentName,
    abilities,
    busy,
    onAssign,
    onClose,
    onMarkRead,
}: ConversationHeaderProps) {
    const { translate: t } = useI18n();
    const orgId = conversation.org_id;
    const name = conversationName(conversation);
    const closed = conversation.status === "closed";
    const origin = [channelLabel, departmentName]
        .filter((value) => value.trim() !== "")
        .join(" · ");

    return (
        <header className="poph-conv-head">
            <Link
                className="poph-conv-head__back"
                to={`/orgs/${encodeURIComponent(orgId)}/inbox`}
            >
                <IconArrowLeft size={14} aria-hidden="true" />
                {t("conversation.backToInbox")}
            </Link>
            <div className="poph-conv-head__identity">
                <SofaAvatar
                    name={name === "" ? "?" : name}
                    size={36}
                    identity="clients"
                    className="poph-conv-head__avatar"
                />
                <div className="poph-conv-head__texts">
                    <h1 className="poph-conv-head__title">{name === "" ? "—" : name}</h1>
                    {origin !== "" && (
                        <p className="poph-conv-head__origin">{origin}</p>
                    )}
                </div>
            </div>
            <div className="poph-conv-head__actions">
                {abilities.canAssignSelf || abilities.canAssignOthers ? (
                    <SofaButton variant="secondary" size="sm" disabled={closed} onClick={onAssign}>
                        {t("conversation.assign")}
                    </SofaButton>
                ) : null}
                {abilities.canMarkRead && (
                    <SofaButton variant="subtle" size="sm" loading={busy} onClick={onMarkRead}>
                        {t("conversation.markAsRead")}
                    </SofaButton>
                )}
                {abilities.canClose && !closed && (
                    <SofaButton variant="subtle" size="sm" disabled={busy} onClick={onClose}>
                        {t("conversation.close")}
                    </SofaButton>
                )}
            </div>
        </header>
    );
}
