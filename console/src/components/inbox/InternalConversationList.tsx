import { useMemo, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import {
    IconMessage,
    IconPlus,
    SofaAvatar,
    SofaAvatarGroup,
    SofaButton,
    SofaCountChip,
    SofaEmptyState,
    SofaFilterToggle,
    SofaSearchField,
    SofaSegmentedPresets,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { InternalConversation } from "../../api/internalChat";
import { useI18n } from "../../i18n";
import { InboxDenied, InboxEmpty, InboxError, InboxListSkeleton } from "./InboxStates";
import { relativeStamp } from "./inboxData";
import {
    actorLabel,
    isGroup,
    lastActivityAt,
    participantIds,
    type InternalNames,
    type InternalPreview,
} from "../internal/internalData";
import { useInternalInbox } from "./internalInbox";
import { InternalNewConversationModal } from "./InternalNewConversationModal";
import "../../styles/internal.css";

type InternalRowProps = {
    conversation: InternalConversation;
    title: string;
    names: InternalNames;
    preview: InternalPreview | null;
    pending: boolean;
    unread: number;
    active: boolean;
    now: number;
    meta: string;
};

function InternalRow({
    conversation,
    title,
    names,
    preview,
    pending,
    unread,
    active,
    now,
    meta,
}: InternalRowProps) {
    const { translate: t } = useI18n();
    const group = isGroup(conversation);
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
                        meta !== "" && <span className="poph-internal-row__meta">{meta}</span>
                    )}
                </span>
                <span className="poph-internal-row__previewline">
                    <span className="poph-internal-row__preview">{previewText}</span>
                    <span className="poph-internal-row__time">{relativeStamp(at, now, t)}</span>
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
    t: ReturnType<typeof useI18n>["translate"],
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

export function InternalConversationList() {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const inbox = useInternalInbox();
    const [search, setSearch] = useState("");
    const [unreadOnly, setUnreadOnly] = useState(false);

    const visible = useMemo(() => {
        const query = search.trim().toLowerCase();
        return inbox.conversations.filter((conversation) => {
            if (unreadOnly && (inbox.unread[conversation.id] ?? 0) === 0) return false;
            if (query === "") return true;
            const title = inbox.conversationTitleOf(conversation).toLowerCase();
            if (title.includes(query)) return true;
            return conversation.participants.some((participant) =>
                actorLabel(participant.actor_id, inbox.names).toLowerCase().includes(query),
            );
        });
    }, [inbox, search, unreadOnly]);

    const filtered = search.trim() !== "" || unreadOnly;
    const forbidden = inbox.listError instanceof ApiError && inbox.listError.status === 403;
    const summary =
        visible.length === 1
            ? t("internal.conversationsCountOne", { count: visible.length })
            : t("internal.conversationsCountMany", { count: visible.length });

    const clearFilters = () => {
        setSearch("");
        setUnreadOnly(false);
    };

    const metaOf = (conversation: InternalConversation): string => {
        if (isGroup(conversation)) return "";
        const other = conversation.participants.find(
            (participant) => participant.actor_id !== inbox.selfId,
        );
        if (other === undefined) return "";
        const departmentId = inbox.memberDepartments[other.actor_id];
        if (departmentId === undefined) return "";
        return inbox.departmentNames[departmentId] ?? "";
    };

    const listBody =
        inbox.listLoading && inbox.conversations.length === 0 ? (
            <InboxListSkeleton />
        ) : forbidden ? (
            <InboxDenied onBack={() => navigate(`/orgs/${encodeURIComponent(inbox.orgId)}/inbox`)} />
        ) : inbox.listError !== null && inbox.conversations.length === 0 ? (
            <InboxError
                error={inbox.listError}
                onRetry={inbox.reloadList}
                onBack={() => navigate(`/orgs/${encodeURIComponent(inbox.orgId)}/inicio`)}
            />
        ) : visible.length === 0 ? (
            filtered ? (
                <SofaEmptyState
                    icon={<IconMessage size={22} aria-hidden="true" />}
                    title={t("internal.filteredEmptyTitle")}
                    description={t("internal.filteredEmptyDescription")}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={clearFilters}>
                            {t("internal.clearFilters")}
                        </SofaButton>
                    }
                />
            ) : (
                <InboxEmpty variant="internal" onAction={() => inbox.setNewOpen(true)} />
            )
        ) : (
            <ul className="poph-internal-list">
                {visible.map((conversation) => (
                    <li className="poph-internal-list__item" key={conversation.id}>
                        <InternalRow
                            conversation={conversation}
                            title={inbox.conversationTitleOf(conversation)}
                            names={inbox.names}
                            preview={inbox.previews[conversation.id] ?? null}
                            pending={inbox.pending[conversation.id] === true}
                            unread={inbox.unread[conversation.id] ?? 0}
                            active={conversation.id === inbox.selectedId}
                            now={Date.now()}
                            meta={metaOf(conversation)}
                        />
                    </li>
                ))}
            </ul>
        );

    return (
        <section className="poph-inbox poph-internal-col">
            <header className="poph-inbox-head poph-internal-col__head">
                <div className="poph-inbox-head__top">
                    <div className="poph-inbox-head__titleline">
                        <h1 className="poph-inbox-head__title">{t("internal.pageTitle")}</h1>
                        {!inbox.listLoading && inbox.listError === null && (
                            <SofaCountChip className="poph-internal-col__count">
                                {inbox.conversationsCount}
                            </SofaCountChip>
                        )}
                    </div>
                    {inbox.canWrite && (
                        <SofaButton
                            className="poph-internal-col__new"
                            variant="primary"
                            size="sm"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={() => inbox.setNewOpen(true)}
                        >
                            {t("internal.newConversation")}
                        </SofaButton>
                    )}
                </div>
                <SofaSegmentedPresets
                    className="poph-inbox-presets poph-internal-col__scope"
                    label={t("inbox.scopeLabel")}
                    items={[
                        { id: "service", label: t("internal.scopeService") },
                        { id: "internal", label: t("internal.scopeInternal") },
                    ]}
                    value="internal"
                    onChange={(next) => {
                        if (next === "service") {
                            navigate(`/orgs/${encodeURIComponent(inbox.orgId)}/inbox`);
                        }
                    }}
                />
                <div className="poph-inbox-searchline">
                    <SofaSearchField
                        className="poph-inbox-searchline__field"
                        label={t("internal.searchLabel")}
                        value={search}
                        onValueChange={setSearch}
                        placeholder={t("internal.searchPlaceholder")}
                        clearLabel={t("internal.clearFilters")}
                        size="md"
                    />
                </div>
                <div className="poph-internal-col__filterline">
                    <SofaFilterToggle
                        label={t("internal.filterUnread")}
                        pressed={unreadOnly}
                        onChange={setUnreadOnly}
                    />
                    <span className="poph-internal-col__summary">{summary}</span>
                </div>
            </header>

            <div className="poph-inbox-body poph-internal-col__body">{listBody}</div>

            <InternalNewConversationModal
                open={inbox.newOpen}
                onOpenChange={inbox.setNewOpen}
                actors={inbox.newCandidates}
                names={inbox.names}
                creating={inbox.creating}
                error={inbox.createError}
                onCreate={inbox.startConversation}
            />
        </section>
    );
}
