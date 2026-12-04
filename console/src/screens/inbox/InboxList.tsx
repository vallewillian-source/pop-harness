import { useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
    SofaButton,
    SofaCountChip,
    SofaFilterSelect,
    SofaFilterToggle,
    SofaSearchField,
    SofaSegmentedPresets,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { InboxConversationRow } from "../../components/inbox/InboxConversationRow";
import {
    InboxDenied,
    InboxEmpty,
    InboxError,
    InboxListSkeleton,
} from "../../components/inbox/InboxStates";
import {
    EMPTY_INBOX_FILTERS,
    INBOX_CHANNELS,
    channelKey,
    hasActiveInboxFilters,
    useInboxConversations,
    useInboxDepartments,
    type InboxFilters,
    type InboxScope,
} from "../../components/inbox/inboxData";
import "../../styles/inbox.css";

export function InboxList() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { session } = useSession();
    const departments = useInboxDepartments(orgId);
    const [filters, setFilters] = useState<InboxFilters>(EMPTY_INBOX_FILTERS);
    const list = useInboxConversations(orgId, filters);

    const orgName = session?.orgs.find((org) => org.id === orgId)?.name ?? "";
    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const now = Date.now();

    const departmentNames = useMemo(() => {
        const names = new Map<string, string>();
        for (const department of departments) names.set(department.id, department.name);
        return names;
    }, [departments]);

    const forbidden = list.error instanceof ApiError && list.error.status === 403;
    const filtered = hasActiveInboxFilters(filters);
    const summary =
        list.items.length === 1
            ? t("inbox.showingCountOne")
            : t("inbox.showingCountMany", { count: list.items.length });

    const update = (change: Partial<InboxFilters>) =>
        setFilters((previous) => ({ ...previous, ...change }));

    const goHome = () => navigate(`/orgs/${encodeURIComponent(orgId)}/inicio`);

    const emptyAction = () => {
        if (filters.scope === "mine") {
            update({ scope: "queue" });
            return;
        }
        setFilters(EMPTY_INBOX_FILTERS);
    };

    const scopeItems: Array<{ id: InboxScope; label: string }> = [
        { id: "all", label: t("inbox.scopeAll") },
        { id: "queue", label: t("inbox.scopeQueue") },
        { id: "mine", label: t("inbox.scopeMine") },
    ];

    return (
        <section className="poph-inbox">
            <header className="poph-inbox-head">
                <div className="poph-inbox-head__top">
                    <div className="poph-inbox-head__texts">
                        <p className="poph-inbox-head__eyebrow">
                            {orgName === "" ? t("inbox.pageTitle") : t("inbox.eyebrow", { org: orgName })}
                        </p>
                        <div className="poph-inbox-head__titleline">
                            <h1 className="poph-inbox-head__title">{t("inbox.pageTitle")}</h1>
                            {!list.loading && list.error === null && list.items.length > 0 && (
                                <SofaCountChip className="poph-inbox-head__count">
                                    {list.items.length}
                                </SofaCountChip>
                            )}
                        </div>
                        <p className="poph-inbox-head__description">{t("inbox.pageDescription")}</p>
                    </div>
                    <div className="poph-inbox-head__actions">
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={() =>
                                navigate(`/orgs/${encodeURIComponent(orgId)}/inbox/internal`)
                            }
                        >
                            {t("inbox.scopeInternal")}
                        </SofaButton>
                    </div>
                </div>
                <SofaSegmentedPresets
                    className="poph-inbox-tabs"
                    label={t("inbox.scopeLabel")}
                    items={scopeItems}
                    value={filters.scope}
                    onChange={(scope) => update({ scope })}
                />
            </header>

            <div className="poph-inbox-toolbar">
                <div className="poph-inbox-toolbar__left">
                    <SofaSearchField
                        className="poph-inbox-toolbar__search"
                        label={t("inbox.searchLabel")}
                        value={filters.search}
                        onValueChange={(search) => update({ search })}
                        placeholder={t("inbox.searchPlaceholder")}
                        clearLabel={t("inbox.clearFilters")}
                        size="md"
                    />
                    <SofaFilterSelect
                        label={t("inbox.filterChannel")}
                        value={filters.channel}
                        onChange={(channel) => update({ channel })}
                        options={[
                            { value: "all", label: t("inbox.allChannels") },
                            ...INBOX_CHANNELS.map((channel) => {
                                const key = channelKey(channel);
                                return {
                                    value: channel,
                                    label: key === null ? channel : t(key),
                                };
                            }),
                        ]}
                    />
                    <SofaFilterSelect
                        label={t("inbox.filterDepartment")}
                        value={filters.department}
                        onChange={(department) => update({ department })}
                        options={[
                            { value: "all", label: t("inbox.allDepartments") },
                            ...departments.map((department) => ({
                                value: department.id,
                                label: department.name,
                            })),
                        ]}
                    />
                    <SofaFilterToggle
                        label={t("inbox.filterUnread")}
                        pressed={filters.unread}
                        onChange={(unread) => update({ unread })}
                    />
                    {filtered && (
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={() => setFilters(EMPTY_INBOX_FILTERS)}
                        >
                            {t("inbox.clearFilters")}
                        </SofaButton>
                    )}
                </div>
                <span className="poph-inbox-toolbar__summary">{summary}</span>
            </div>

            <div className="poph-inbox-body">
                {list.loading ? (
                    <InboxListSkeleton />
                ) : forbidden ? (
                    <InboxDenied onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox`)} />
                ) : list.error !== null && list.items.length === 0 ? (
                    <InboxError onRetry={list.reload} onBack={goHome} />
                ) : list.items.length === 0 ? (
                    <InboxEmpty
                        variant={filters.scope === "mine" ? "mine" : "filtered"}
                        onAction={emptyAction}
                    />
                ) : (
                    <>
                        <ul className="poph-inbox-list">
                            {list.items.map((conversation) => (
                                <li className="poph-inbox-list__item" key={conversation.id}>
                                    <InboxConversationRow
                                        conversation={conversation}
                                        actorId={actorId}
                                        actorName={actorName}
                                        departmentName={
                                            conversation.target_department_id === null
                                                ? undefined
                                                : departmentNames.get(conversation.target_department_id)
                                        }
                                        now={now}
                                    />
                                </li>
                            ))}
                        </ul>
                        {list.nextCursor !== null && (
                            <div className="poph-inbox-more">
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    loading={list.loadingMore}
                                    onClick={list.loadMore}
                                >
                                    {t("inbox.loadMore")}
                                </SofaButton>
                            </div>
                        )}
                    </>
                )}
            </div>
        </section>
    );
}
