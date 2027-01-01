import { useMemo, useState } from "react";
import { Link, useMatch, useNavigate } from "react-router-dom";
import {
    IconPlus,
    IconUsers,
    SofaAvatar,
    SofaCountChip,
    SofaFilterSelect,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import type { InternalConversation } from "../../api/internalChat";
import { formatPhone } from "../../i18n/format";
import { useI18n } from "../../i18n";
import type { Locale } from "../../i18n/types";
import { messagePreviewText } from "../../media/mediaText";
import {
    InboxDenied,
    InboxError,
    InboxListSkeleton,
    InternalWelcome,
    ListNoResults,
} from "./InboxStates";
import { InboxListHeader, type InboxActiveFilter, type InboxListTab } from "./InboxListHeader";
import {
    compactStamp,
    conversationName as inboxConversationName,
    conversationTimestamp,
    useInboxWhatsappNumbers,
    useMemberLineOwner,
    viaNumberFor,
} from "./inboxData";
import { InboxConvItem } from "./InboxConvItem";
import { useIsMobile } from "./responsive";
import { InboxMobileBar } from "./InboxMobileBar";
import { useSession } from "../../session/Session";
import {
    actorLabel,
    isGroup,
    lastActivityAt,
    type InternalNames,
    type InternalPreview,
} from "../internal/internalData";
import { useInternalInbox } from "./internalInbox";
import { InternalNewConversationModal } from "./InternalNewConversationModal";
import { ActiveContactModal } from "../contacts/activeContact";
import "../../styles/internal.css";

type InternalTab = "all" | "unread" | "direct" | "group";

type ListEntry =
    | { kind: "internal"; conversation: InternalConversation; at: number }
    | { kind: "personal"; conversation: InboxConversation; at: number };

type Translate = ReturnType<typeof useI18n>["translate"];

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
    const { translate: t, locale } = useI18n();
    const group = isGroup(conversation);
    const details = group
        ? t("internal.groupMembers", { count: conversation.participants.length })
        : [t("internal.directWith"), meta].filter((value) => value !== "").join(" · ");
    const previewParts = previewOf(preview, group, names, pending, details, t, locale);
    const at = lastActivityAt(conversation);
    const to = `/orgs/${encodeURIComponent(conversation.org_id)}/inbox/internal/${encodeURIComponent(
        conversation.id,
    )}`;
    const className = [
        "poph-conv-item",
        "poph-conv-item--internal",
        active ? "poph-conv-item--selected" : "",
        unread > 0 ? "poph-conv-item--unread" : "poph-conv-item--read",
    ]
        .filter((value) => value !== "")
        .join(" ");

    return (
        <li className={className} data-conversation-id={conversation.id}>
            <Link
                to={to}
                className="poph-conv-item__row"
                title={details}
                aria-description={details}
                aria-current={active ? "page" : undefined}
            >
                <span className="poph-conv-item__avatarwrap">
                    <SofaAvatar
                        className="poph-conv-item__avatar"
                        name={title === "" ? "?" : title}
                        size={32}
                        identity="members"
                    />
                    {group && (
                        <span
                            className="poph-conv-item__badge poph-conv-item__badge--group"
                            aria-hidden="true"
                        >
                            {conversation.participants.length > 9
                                ? "9+"
                                : conversation.participants.length}
                        </span>
                    )}
                </span>
                <span className="poph-conv-item__body">
                    <span className="poph-conv-item__line">
                        <span className="poph-conv-item__name">{title}</span>
                        <time className="poph-conv-item__time">{compactStamp(at, now, t)}</time>
                    </span>
                    <span className="poph-conv-item__line poph-conv-item__previewline">
                        <span
                            className={
                                previewParts.fallback === true
                                    ? "poph-conv-item__preview poph-conv-item__preview--meta"
                                    : "poph-conv-item__preview"
                            }
                        >
                            {previewParts.author !== null && (
                                <span className="poph-conv-item__author">
                                    {previewParts.author}:{" "}
                                </span>
                            )}
                            {previewParts.text}
                        </span>
                        {unread > 0 && (
                            <SofaCountChip className="poph-conv-item__unread poph-conv-item__unread--attention">
                                {unread > 99 ? "99+" : unread}
                            </SofaCountChip>
                        )}
                    </span>
                </span>
            </Link>
        </li>
    );
}

function PersonalRow({
    conversation,
    actorId,
    actorName,
    active,
    now,
    viaNumber,
    names,
    selfId,
    selfName,
}: {
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    active: boolean;
    now: number;
    viaNumber?: string;
    names: InternalNames;
    selfId: string | null;
    selfName: string;
}) {
    const { translate: t } = useI18n();
    const memberOwner = useMemberLineOwner(conversation);
    const ownerActorId = conversation.channel_owner_actor_id?.trim() ?? "";
    const ownName =
        ownerActorId !== "" && ownerActorId === selfId ? selfName.trim() : "";
    const knownName = ownName !== "" ? ownName : (names[ownerActorId]?.trim() ?? "");
    const ownerName = knownName !== "" ? knownName : (memberOwner?.name.trim() ?? "");
    const memberLabel =
        ownerName === "" ? undefined : t("internal.personalLineMeta", { name: ownerName });
    return (
        <InboxConvItem
            conversation={conversation}
            actorId={actorId}
            actorName={actorName}
            now={now}
            selected={active}
            viaNumber={viaNumber}
            to={`/orgs/${encodeURIComponent(conversation.org_id)}/inbox/internal/line/${encodeURIComponent(
                conversation.id,
            )}`}
            memberLabel={memberLabel}
        />
    );
}

function previewOf(
    preview: InternalPreview | null,
    group: boolean,
    names: InternalNames,
    pending: boolean,
    fallback: string,
    t: Translate,
    locale: Locale,
): { author: string | null; text: string; fallback?: boolean } {
    if (preview !== null) {
        const author = preview.author ?? null;
        const serverName = preview.authorName?.trim() ?? "";
        const label =
            serverName !== ""
                ? serverName
                : author !== null
                  ? actorLabel(author, names)
                  : "";
        return {
            author: group && author !== null ? label : null,
            text: messagePreviewText({ text: preview.text, media: preview.media ?? null }, locale),
        };
    }
    if (pending) return { author: null, text: t("internal.newMessagePreview") };
    return { author: null, text: fallback, fallback: true };
}

export function InternalConversationList() {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const mobile = useIsMobile();
    const inbox = useInternalInbox();
    const { session, canAdmin } = useSession();
    const orgName = session?.orgs.find((item) => item.id === inbox.orgId)?.name ?? "";
    const accountName = session?.user?.display_name ?? "";
    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const lineMatch = useMatch("/orgs/:orgId/inbox/internal/line/:conversationId");
    const selectedPersonalId = lineMatch?.params.conversationId ?? null;
    const whatsappNumbers = useInboxWhatsappNumbers(inbox.orgId);
    const [search, setSearch] = useState("");
    const [tab, setTab] = useState<InternalTab>("all");
    const [department, setDepartment] = useState("all");
    const [filterOpen, setFilterOpen] = useState(false);
    const [startOpen, setStartOpen] = useState(false);

    const departmentsOf = useMemo(
        () => (conversation: InternalConversation) =>
            conversation.participants
                .filter((participant) => participant.actor_id !== inbox.selfId)
                .map((participant) => inbox.memberDepartments[participant.actor_id])
                .filter((value): value is string => value !== undefined),
        [inbox.memberDepartments, inbox.selfId],
    );

    const matchesSearchAndDepartment = useMemo(() => {
        const query = search.trim().toLowerCase();
        return (conversation: InternalConversation) => {
            if (department !== "all" && !departmentsOf(conversation).includes(department)) {
                return false;
            }
            if (query === "") return true;
            const title = inbox.conversationTitleOf(conversation).toLowerCase();
            if (title.includes(query)) return true;
            return conversation.participants.some((participant) =>
                actorLabel(participant.actor_id, inbox.names).toLowerCase().includes(query),
            );
        };
    }, [department, departmentsOf, inbox, search]);

    const matchesPersonalSearch = useMemo(() => {
        const query = search.trim().toLowerCase();
        const digits = query.replace(/\D/g, "");
        return (conversation: InboxConversation) => {
            if (query === "") return true;
            const name = inboxConversationName(conversation).toLowerCase();
            if (name.includes(query)) return true;
            const peer = conversation.external_peer?.trim() ?? "";
            if (peer.toLowerCase().includes(query)) return true;
            const formatted = formatPhone(peer).toLowerCase();
            if (formatted.includes(query)) return true;
            const peerDigits = peer.replace(/\D/g, "");
            return digits !== "" && peerDigits.includes(digits);
        };
    }, [search]);

    const base = useMemo<ListEntry[]>(() => {
        const internal: ListEntry[] = inbox.conversations
            .filter(matchesSearchAndDepartment)
            .map((conversation) => ({
                kind: "internal",
                conversation,
                at: lastActivityAt(conversation),
            }));
        const personal: ListEntry[] = inbox.personalConversations
            .filter(matchesPersonalSearch)
            .map((conversation) => ({
                kind: "personal",
                conversation,
                at: conversationTimestamp(conversation),
            }));
        return [...internal, ...personal].sort((left, right) => {
            if (left.at !== right.at) return right.at - left.at;
            const leftId = left.conversation.id;
            const rightId = right.conversation.id;
            return leftId < rightId ? -1 : leftId > rightId ? 1 : 0;
        });
    }, [inbox.conversations, inbox.personalConversations, matchesPersonalSearch, matchesSearchAndDepartment]);

    const unreadOf = (entry: ListEntry): number =>
        entry.kind === "internal"
            ? (inbox.unread[entry.conversation.id] ?? 0)
            : (entry.conversation.unread ?? 0);

    const inTab = (entry: ListEntry, id: InternalTab): boolean => {
        switch (id) {
            case "all":
                return true;
            case "unread":
                return unreadOf(entry) > 0;
            case "direct":
                return entry.kind === "internal" && !isGroup(entry.conversation);
            case "group":
                return entry.kind === "internal" && isGroup(entry.conversation);
        }
    };

    const visible = base.filter((entry) => inTab(entry, tab));
    const countOf = (id: InternalTab) => base.filter((entry) => inTab(entry, id)).length;

    const tabs: InboxListTab<InternalTab>[] = [
        {
            id: "all",
            label: t("internal.tabAll"),
            short: t("internal.tabAll"),
            count: countOf("all"),
        },
        {
            id: "unread",
            label: t("internal.tabUnread"),
            short: t("internal.tabUnreadShort"),
            count: countOf("unread"),
            attention: true,
        },
        {
            id: "direct",
            label: t("internal.tabDirect"),
            short: t("internal.tabDirect"),
            count: countOf("direct"),
        },
        {
            id: "group",
            label: t("internal.tabGroups"),
            short: t("internal.tabGroups"),
            count: countOf("group"),
        },
    ];

    const departmentOptions = [
        { value: "all", label: t("internal.allDepartments") },
        ...Object.entries(inbox.departmentNames).map(([id, name]) => ({
            value: id,
            label: name,
        })),
    ];

    const activeFilters: InboxActiveFilter[] =
        department === "all"
            ? []
            : [
                  {
                      id: "department",
                      label: `${t("internal.filterDepartment")}: ${
                          inbox.departmentNames[department] ?? department
                      }`,
                      remove: () => setDepartment("all"),
                  },
              ];

    const filtered = search.trim() !== "" || tab !== "all" || department !== "all";
    const forbidden = inbox.listError instanceof ApiError && inbox.listError.status === 403;

    const clearFilters = () => {
        setSearch("");
        setTab("all");
        setDepartment("all");
    };

    const metaOf = (conversation: InternalConversation): string => {
        if (isGroup(conversation)) return "";
        const departmentId = departmentsOf(conversation)[0];
        if (departmentId === undefined) return "";
        return inbox.departmentNames[departmentId] ?? "";
    };

    const now = Date.now();

    const listBody =
        inbox.listLoading &&
        inbox.conversations.length === 0 &&
        inbox.personalConversations.length === 0 ? (
            <InboxListSkeleton />
        ) : forbidden ? (
            <InboxDenied onBack={() => navigate(`/orgs/${encodeURIComponent(inbox.orgId)}/inbox`)} />
        ) : inbox.listError !== null &&
          inbox.conversations.length === 0 &&
          inbox.personalConversations.length === 0 ? (
            <InboxError
                error={inbox.listError}
                onRetry={inbox.reloadList}
                onBack={() => navigate(`/orgs/${encodeURIComponent(inbox.orgId)}/inicio`)}
            />
        ) : visible.length === 0 ? (
            filtered ? (
                <ListNoResults
                    title={t("internal.filteredEmptyTitle")}
                    description={
                        search.trim() === ""
                            ? t("internal.filteredEmptyDescription")
                            : t("internal.filteredEmptySearch", { query: search.trim() })
                    }
                    clearLabel={t("internal.clearFilters")}
                    onClear={clearFilters}
                />
            ) : (
                <InternalWelcome
                    onStart={inbox.canWrite ? () => setStartOpen(true) : undefined}
                    onStartGroup={inbox.canWrite ? () => inbox.setNewOpen(true) : undefined}
                />
            )
        ) : (
            <div className="poph-inbox-listwrap" aria-label={t("internal.pageTitle")}>
                <ul className="poph-inbox-list">
                    {visible.map((entry) =>
                        entry.kind === "internal" ? (
                            <InternalRow
                                key={`internal:${entry.conversation.id}`}
                                conversation={entry.conversation}
                                title={inbox.conversationTitleOf(entry.conversation)}
                                names={inbox.names}
                                preview={inbox.previews[entry.conversation.id] ?? null}
                                pending={inbox.pending[entry.conversation.id] === true}
                                unread={inbox.unread[entry.conversation.id] ?? 0}
                                active={entry.conversation.id === inbox.selectedId}
                                now={now}
                                meta={metaOf(entry.conversation)}
                            />
                        ) : (
                            <PersonalRow
                                key={`personal:${entry.conversation.id}`}
                                conversation={entry.conversation}
                                actorId={actorId}
                                actorName={actorName}
                                active={entry.conversation.id === selectedPersonalId}
                                now={now}
                                viaNumber={viaNumberFor(entry.conversation, whatsappNumbers)}
                                names={inbox.names}
                                selfId={inbox.selfId}
                                selfName={inbox.selfName}
                            />
                        ),
                    )}
                </ul>
            </div>
        );

    return (
        <section className="poph-inbox poph-internal-col">
            {mobile && (
                <InboxMobileBar orgId={inbox.orgId} orgName={orgName} accountName={accountName} />
            )}
            <InboxListHeader
                title={t("internal.pageTitle")}
                live={inbox.feedStatus === "open" || inbox.feedStatus === "idle"}
                action={
                    inbox.canWrite ? (
                        <>
                            <SofaIconButton
                                className="poph-inbox-head__new"
                                label={t("internal.newConversation")}
                                size={28}
                                onClick={() => setStartOpen(true)}
                            >
                                <IconPlus size={16} />
                            </SofaIconButton>
                            <SofaIconButton
                                className="poph-inbox-head__new"
                                label={t("internal.newGroup")}
                                size={28}
                                onClick={() => inbox.setNewOpen(true)}
                            >
                                <IconUsers size={16} />
                            </SofaIconButton>
                        </>
                    ) : undefined
                }
                search={search}
                onSearch={setSearch}
                searchLabel={t("internal.searchLabel")}
                searchPlaceholder={t("internal.searchPlaceholder")}
                clearLabel={t("internal.clearFilters")}
                mobile={mobile}
                filterOpen={filterOpen}
                onFilterOpenChange={setFilterOpen}
                filtersActive={department !== "all"}
                filterPanel={
                    <SofaFilterSelect
                        label={t("internal.filterDepartment")}
                        value={department}
                        onChange={setDepartment}
                        options={departmentOptions}
                    />
                }
                activeFilters={activeFilters}
                onClearFilters={() => setDepartment("all")}
                tabsLabel={t("internal.tabsLabel")}
                tabs={tabs}
                tab={tab}
                onTab={setTab}
            />

            <div className="poph-inbox-body">
                {mobile && filterOpen && (
                    <div className="poph-inbox-filter__panel poph-inbox-filter__panel--inline">
                        <SofaFilterSelect
                            label={t("internal.filterDepartment")}
                            value={department}
                            onChange={(value) => {
                                setDepartment(value);
                                setFilterOpen(false);
                            }}
                            options={departmentOptions}
                        />
                    </div>
                )}
                {listBody}
            </div>

            <InternalNewConversationModal
                open={inbox.newOpen}
                onOpenChange={inbox.setNewOpen}
                initialType="group"
                actors={inbox.newCandidates}
                names={inbox.names}
                creating={inbox.creating}
                error={inbox.createError}
                onCreate={inbox.startConversation}
            />

            <ActiveContactModal
                orgId={inbox.orgId}
                open={startOpen}
                onOpenChange={setStartOpen}
                canConfigureChannels={canAdmin}
                currentActorId={inbox.selfId}
            />
        </section>
    );
}
