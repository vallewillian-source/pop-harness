import {
    useCallback,
    useEffect,
    useMemo,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { useMatch, useNavigate, useParams } from "react-router-dom";
import {
    IconSliders,
    SofaButton,
    SofaCountChip,
    SofaFilterSelect,
    SofaFilterToggle,
    SofaIconButton,
    SofaSearchField,
    SofaSectionHeader,
    SofaSegmentedPresets,
    SofaStatusIndicator,
    SofaToggleChip,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { takeoverConversation } from "../../api/conversation";
import { useAffordance } from "../../assistant";
import type { OrgEvent } from "../../api/events";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { InboxConvItem } from "../../components/inbox/InboxConvItem";
import { InboxFilterDrawer } from "../../components/inbox/InboxFilterDrawer";
import { InboxMobileBar } from "../../components/inbox/InboxMobileBar";
import { InternalConversationList } from "../../components/inbox/InternalConversationList";
import {
    InboxDenied,
    InboxEmpty,
    InboxError,
    InboxFeedBanner,
    InboxListSkeleton,
} from "../../components/inbox/InboxStates";
import { useIsMobile } from "../../components/inbox/responsive";
import { InstallBanner, PushBanner } from "../../components/pwa/PwaBanners";
import {
    EMPTY_INBOX_FILTERS,
    INBOX_CHANNELS,
    channelKey,
    hasActiveInboxFilters,
    hasPopoverFilters,
    inboxCounts,
    partitionInbox,
    useInboxConversations,
    useInboxDepartments,
    type InboxFilters,
    type InboxScope,
    type InboxStatus,
} from "../../components/inbox/inboxData";
import "../../styles/inbox.css";

const TURN_START_EVENTS = new Set(["turn.started", "turn.streaming", "turn.created"]);
const TURN_END_EVENTS = new Set([
    "turn.ended",
    "turn.finished",
    "turn.done",
    "turn.failed",
]);

function streamingConversations(events: OrgEvent[]): Set<string> {
    const streaming = new Set<string>();
    for (const event of events) {
        const conversationId = event.conversationId;
        if (conversationId === null) continue;
        const flag = event.data["streaming"];
        if (event.kind === "message.created") {
            streaming.delete(conversationId);
        } else if (flag === true) {
            streaming.add(conversationId);
        } else if (flag === false) {
            streaming.delete(conversationId);
        } else if (TURN_START_EVENTS.has(event.kind)) {
            streaming.add(conversationId);
        } else if (TURN_END_EVENTS.has(event.kind)) {
            streaming.delete(conversationId);
        }
    }
    return streaming;
}

function conversationPath(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`;
}

export function InboxList() {
    const internal = useMatch("/orgs/:orgId/inbox/internal/*");
    if (internal !== null) return <InternalConversationList />;
    return <ExternalInboxList />;
}

function ExternalInboxList() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { session, canWrite } = useSession();
    const mobile = useIsMobile();
    const org = session?.orgs.find((item) => item.id === orgId);
    const orgName = org?.name ?? "";
    const accountName = session?.user?.display_name ?? "";
    const departments = useInboxDepartments(orgId);
    const [filters, setFilters] = useState<InboxFilters>(EMPTY_INBOX_FILTERS);
    const [filterOpen, setFilterOpen] = useState(false);
    const [assumingId, setAssumingId] = useState<string | null>(null);
    const [actionError, setActionError] = useState<string | null>(null);
    const [cursorId, setCursorId] = useState<string | null>(null);
    const filterRef = useRef<HTMLDivElement | null>(null);
    const list = useInboxConversations(orgId, filters);
    const conversationMatch = useMatch("/orgs/:orgId/inbox/:conversationId");
    const matchedId = conversationMatch?.params.conversationId ?? null;
    const selectedId = matchedId === "internal" ? null : matchedId;
    const feed = useOrgEvents(orgId, {
        actorId: session?.user?.id ?? null,
        loadUnread: false,
    });

    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const now = Date.now();

    const departmentNames = useMemo(() => {
        const names = new Map<string, string>();
        for (const department of departments) names.set(department.id, department.name);
        return names;
    }, [departments]);

    const department =
        filters.department === "all"
            ? undefined
            : departments.find((item) => item.id === filters.department);
    const departmentActive = filters.department !== "all";
    const grouped =
        filters.scope === "all" &&
        filters.status === "all" &&
        filters.department === "all";
    const groups = grouped ? partitionInbox(list.items, actorId, now) : null;
    const navigable = groups === null ? list.items : [...groups.queue, ...groups.active];
    const navigableSignature = navigable.map((conversation) => conversation.id).join("|");

    const forbidden = list.error instanceof ApiError && list.error.status === 403;
    const filtered = hasActiveInboxFilters(filters);
    const popoverFilters = hasPopoverFilters(filters);
    const counts = inboxCounts(list.items, actorId, list.counts ?? undefined);
    const typing = useMemo(() => streamingConversations(feed.events), [feed.events]);
    const live = feed.status === "open";

    const update = (change: Partial<InboxFilters>) =>
        setFilters((previous) => ({ ...previous, ...change }));

    useEffect(() => {
        if (!filterOpen || mobile) return;
        const onPointerDown = (event: MouseEvent) => {
            const target = event.target;
            if (!(target instanceof Node)) return;
            if (filterRef.current !== null && filterRef.current.contains(target)) return;
            setFilterOpen(false);
        };
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key === "Escape") setFilterOpen(false);
        };
        document.addEventListener("mousedown", onPointerDown);
        document.addEventListener("keydown", onKeyDown);
        return () => {
            document.removeEventListener("mousedown", onPointerDown);
            document.removeEventListener("keydown", onKeyDown);
        };
    }, [filterOpen, mobile]);

    useEffect(() => {
        if (!mobile) return;
        const active = document.querySelector<HTMLElement>(".poph-inbox-tab--active");
        active?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }, [filters.scope, mobile]);

    useEffect(() => {
        if (selectedId !== null && navigable.some((item) => item.id === selectedId)) {
            setCursorId(selectedId);
            return;
        }
        setCursorId((previous) =>
            previous !== null && navigable.some((item) => item.id === previous)
                ? previous
                : (navigable[0]?.id ?? null),
        );
    }, [navigableSignature, selectedId]);

    const goHome = () => navigate(`/orgs/${encodeURIComponent(orgId)}/inicio`);

    const emptyAction = () => {
        if (filters.scope === "mine") {
            update({ scope: "queue" });
            return;
        }
        setFilters(EMPTY_INBOX_FILTERS);
    };

    const clearPopoverFilters = () =>
        update({
            channel: "all",
            department: "all",
            status: "all",
            unread: false,
        });

    const assume = useCallback(
        async (conversationId: string) => {
            setAssumingId(conversationId);
            setActionError(null);
            try {
                await takeoverConversation(orgId, conversationId);
                list.reload();
            } catch {
                setActionError(t("inbox.assumeFailed"));
            } finally {
                setAssumingId(null);
            }
        },
        [list, orgId, t],
    );

    const moveCursor = (delta: number) => {
        if (navigable.length === 0) return;
        const current = cursorId === null ? -1 : navigable.findIndex((item) => item.id === cursorId);
        const base = current < 0 ? 0 : current;
        const next = Math.min(Math.max(base + delta, 0), navigable.length - 1);
        const conversation = navigable[next];
        if (conversation === undefined) return;
        setCursorId(conversation.id);
        const element = document.querySelector(
            `[data-conversation-id="${conversation.id}"] .poph-conv-item__row`,
        );
        element?.scrollIntoView?.({ block: "nearest" });
    };

    const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
        const target = event.target as HTMLElement;
        if (event.key === "ArrowDown") {
            event.preventDefault();
            moveCursor(1);
            return;
        }
        if (event.key === "ArrowUp") {
            event.preventDefault();
            moveCursor(-1);
            return;
        }
        if (event.key === "Enter") {
            if (target.closest("a, button") !== null) return;
            const conversation =
                navigable.find((item) => item.id === cursorId) ?? navigable[0];
            if (conversation === undefined) return;
            event.preventDefault();
            navigate(conversationPath(orgId, conversation.id));
        }
    };

    const scopeTab = (id: InboxScope): {
        id: InboxScope;
        label: string;
        short: string;
        count: number;
        queue?: boolean;
    } => {
        switch (id) {
            case "all":
                return {
                    id,
                    label: t("inbox.presetAll"),
                    short: t("inbox.presetAllShort"),
                    count: counts.all,
                };
            case "queue":
                return {
                    id,
                    label: t("inbox.presetQueue"),
                    short: t("inbox.presetQueueShort"),
                    count: counts.queue,
                    queue: true,
                };
            case "mine":
                return {
                    id,
                    label: t("inbox.presetMine"),
                    short: t("inbox.presetMineShort"),
                    count: counts.mine,
                };
            case "ai":
                return {
                    id,
                    label: t("inbox.presetAi"),
                    short: t("inbox.presetAiShort"),
                    count: counts.ai,
                };
        }
    };
    const scopeOrder: InboxScope[] = mobile
        ? ["mine", "queue", "all", "ai"]
        : ["all", "queue", "mine", "ai"];
    const scopeTabs = scopeOrder.map(scopeTab);

    const channelOptions = [
        { value: "all", label: t("inbox.allChannels") },
        ...INBOX_CHANNELS.map((channel) => {
            const key = channelKey(channel);
            return {
                value: channel,
                label: key === null ? channel : t(key),
            };
        }),
    ];

    const departmentOptions = [
        { value: "all", label: t("inbox.allDepartments") },
        ...departments.map((item) => ({ value: item.id, label: item.name })),
    ];

    const statusOptions = [
        { value: "all", label: t("inbox.filterStatusAll") },
        { value: "open", label: t("inbox.filterStatusOpen") },
        { value: "transferred", label: t("inbox.filterStatusTransferred") },
        { value: "closed", label: t("inbox.filterStatusClosed") },
    ];

    const activeFilters: Array<{ id: string; label: string; remove: () => void }> = [];
    if (filters.channel !== "all") {
        const key = channelKey(filters.channel);
        activeFilters.push({
            id: "channel",
            label: `${t("inbox.filterChannel")}: ${
                key === null ? filters.channel : t(key)
            }`,
            remove: () => update({ channel: "all" }),
        });
    }
    if (filters.department !== "all") {
        activeFilters.push({
            id: "department",
            label: `${t("inbox.filterDepartment")}: ${
                department?.name ?? filters.department
            }`,
            remove: () => update({ department: "all" }),
        });
    }
    if (filters.status !== "all") {
        const option = statusOptions.find((item) => item.value === filters.status);
        activeFilters.push({
            id: "status",
            label: `${t("inbox.filterStatus")}: ${option?.label ?? filters.status}`,
            remove: () => update({ status: "all" }),
        });
    }
    if (filters.unread) {
        activeFilters.push({
            id: "unread",
            label: t("inbox.filterUnread"),
            remove: () => update({ unread: false }),
        });
    }

    useAffordance({
        id: "inbox.scope_all",
        kind: "tab",
        label: t("inbox.scopeAll"),
        active: filters.scope === "all",
        onClick: () => update({ scope: "all", status: "all" }),
    });

    useAffordance({
        id: "inbox.scope_queue",
        kind: "tab",
        label: t("inbox.scopeQueue"),
        active: filters.scope === "queue",
        onClick: () => update({ scope: "queue", status: "all" }),
    });

    useAffordance({
        id: "inbox.scope_mine",
        kind: "tab",
        label: t("inbox.scopeMine"),
        active: filters.scope === "mine",
        onClick: () => update({ scope: "mine", status: "all" }),
    });

    useAffordance({
        id: "inbox.scope_ai",
        kind: "tab",
        label: t("inbox.presetAi"),
        active: filters.scope === "ai",
        onClick: () => update({ scope: "ai", status: "all" }),
    });

    useAffordance({
        id: "inbox.search",
        kind: "text",
        label: t("inbox.searchLabel"),
        value: filters.search,
        onChange: (value) => update({ search: String(value) }),
    });

    useAffordance({
        id: "inbox.filter",
        kind: "select",
        label: t("inbox.filterChannel"),
        value: filters.channel,
        options: channelOptions.map((option) => option.value),
        onChange: (value) => update({ channel: String(value) }),
    });

    useAffordance({
        id: "inbox.filter_department",
        kind: "select",
        label: t("inbox.filterDepartment"),
        value: filters.department,
        options: departmentOptions.map((option) => option.value),
        onChange: (value) => update({ department: String(value) }),
    });

    useAffordance({
        id: "inbox.filter_status",
        kind: "select",
        label: t("inbox.filterStatus"),
        value: filters.status,
        options: statusOptions.map((option) => option.value),
        onChange: (value) => update({ status: String(value) as InboxStatus }),
    });

    useAffordance({
        id: "inbox.filter_unread",
        kind: "toggle",
        label: t("inbox.filterUnread"),
        value: filters.unread,
        onChange: (value) => update({ unread: value === true || value === "true" }),
    });

    useAffordance({
        id: "inbox.clear_filters",
        kind: "button",
        label: t("inbox.clearFilters"),
        visible: filtered,
        onClick: () => setFilters(EMPTY_INBOX_FILTERS),
    });

    useAffordance({
        id: "inbox.internal",
        kind: "button",
        label: t("inbox.scopeInternal"),
        onClick: () => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox/internal`),
    });

    useAffordance({
        id: "inbox.conversation",
        kind: "list",
        label: t("inbox.pageTitle"),
        items: [],
        total: list.items.length,
        visible: !list.loading && list.error === null && list.items.length > 0,
    });

    useAffordance({
        id: "inbox.load_more",
        kind: "button",
        label: t("inbox.loadMore"),
        visible: list.nextCursor !== null,
        enabled: !list.loadingMore,
        onClick: list.loadMore,
    });

    const renderItems = (items: typeof navigable) => (
        <ul className="poph-inbox-list">
            {items.map((conversation) => (
                <InboxConvItem
                    key={conversation.id}
                    conversation={conversation}
                    actorId={actorId}
                    actorName={actorName}
                    departmentName={
                        conversation.target_department_id === null
                            ? undefined
                            : departmentNames.get(conversation.target_department_id)
                    }
                    now={now}
                    selected={selectedId === conversation.id}
                    keyboardActive={cursorId === conversation.id}
                    typing={typing.has(conversation.id)}
                    assuming={assumingId === conversation.id}
                    onAssume={
                        canWrite
                            ? (item) => void assume(item.id)
                            : undefined
                    }
                />
            ))}
        </ul>
    );

    const emptyList =
        list.items.length === 0 ||
        (groups !== null &&
            groups.queue.length === 0 &&
            groups.active.length === 0 &&
            groups.closedToday.length === 0);

    return (
        <section className="poph-inbox">
            {mobile && (
                <InboxMobileBar orgId={orgId} orgName={orgName} accountName={accountName} />
            )}
            <InboxFeedBanner status={feed.status} onReconnect={feed.reconnect} />
            {mobile && <InstallBanner />}
            {mobile && <PushBanner orgId={orgId} />}
            <header className="poph-inbox-head">
                {departmentActive && (
                    <button
                        type="button"
                        className="poph-inbox-head__back"
                        onClick={() => update({ department: "all" })}
                    >
                        {"‹ "}
                        {t("inbox.backAllDepartments")}
                    </button>
                )}
                <div className="poph-inbox-head__top">
                    <div className="poph-inbox-head__titleline">
                        {departmentActive && (
                            <span className="poph-inbox-head__seal" aria-hidden="true">
                                {(department?.name ?? "?").trim().charAt(0).toUpperCase()}
                            </span>
                        )}
                        <h1 className="poph-inbox-head__title">
                            {departmentActive
                                ? department?.name ?? t("inbox.pageTitle")
                                : t("inbox.pageTitle")}
                        </h1>
                        <span
                            className={
                                live
                                    ? "poph-inbox-live"
                                    : "poph-inbox-live poph-inbox-live--reconnecting"
                            }
                        >
                            <SofaStatusIndicator tone={live ? "success" : "attention"}>
                                {live ? t("inbox.live") : t("inbox.liveReconnecting")}
                            </SofaStatusIndicator>
                        </span>
                    </div>
                    <SofaSegmentedPresets
                        className="poph-inbox-presets"
                        label={t("inbox.scopeLabel")}
                        items={[
                            { id: "service", label: t("inbox.scopeService") },
                            { id: "internal", label: t("inbox.scopeInternal") },
                        ]}
                        value="service"
                        onChange={(next) => {
                            if (next === "internal") {
                                navigate(`/orgs/${encodeURIComponent(orgId)}/inbox/internal`);
                            }
                        }}
                    />
                </div>
                <div className="poph-inbox-searchline">
                    <SofaSearchField
                        className="poph-inbox-searchline__field"
                        label={t("inbox.searchLabel")}
                        value={filters.search}
                        onValueChange={(search) => update({ search })}
                        placeholder={t("inbox.searchPlaceholder")}
                        clearLabel={t("inbox.clearFilters")}
                        size="md"
                    />
                    <div className="poph-inbox-filter" ref={filterRef}>
                        {mobile ? (
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                className={
                                    popoverFilters
                                        ? "poph-inbox-filter__label poph-inbox-filter__label--active"
                                        : "poph-inbox-filter__label"
                                }
                                icon={<IconSliders size={16} aria-hidden="true" />}
                                aria-expanded={filterOpen}
                                aria-haspopup="dialog"
                                onClick={() => setFilterOpen((open) => !open)}
                            >
                                {t("inbox.filters")}
                            </SofaButton>
                        ) : (
                            <>
                                <SofaIconButton
                                    className={
                                        popoverFilters
                                            ? "poph-inbox-filter__button poph-inbox-filter__button--active"
                                            : "poph-inbox-filter__button"
                                    }
                                    label={t("inbox.filters")}
                                    size={32}
                                    aria-expanded={filterOpen}
                                    aria-haspopup="dialog"
                                    onClick={() => setFilterOpen((open) => !open)}
                                >
                                    <IconSliders size={16} />
                                </SofaIconButton>
                                {filterOpen && (
                                    <div
                                        className="poph-inbox-filter__panel"
                                        role="dialog"
                                        aria-label={t("inbox.filters")}
                                    >
                                        <SofaFilterSelect
                                            label={t("inbox.filterChannel")}
                                            value={filters.channel}
                                            onChange={(channel) => update({ channel })}
                                            options={channelOptions}
                                        />
                                        <SofaFilterSelect
                                            label={t("inbox.filterDepartment")}
                                            value={filters.department}
                                            onChange={(departmentId) =>
                                                update({ department: departmentId })
                                            }
                                            options={departmentOptions}
                                        />
                                        <SofaFilterSelect
                                            label={t("inbox.filterStatus")}
                                            value={filters.status}
                                            onChange={(status) =>
                                                update({ status: status as InboxStatus })
                                            }
                                            options={statusOptions}
                                        />
                                        <SofaFilterToggle
                                            label={t("inbox.filterUnread")}
                                            pressed={filters.unread}
                                            onChange={(unread) => update({ unread })}
                                        />
                                    </div>
                                )}
                            </>
                        )}
                    </div>
                </div>
                {activeFilters.length > 0 && (
                    <div className="poph-inbox-filters">
                        {activeFilters.map((filter) => (
                            <SofaToggleChip
                                key={filter.id}
                                active
                                aria-label={`${filter.label} — ${t("inbox.clearFilterShort")}`}
                                onClick={filter.remove}
                            >
                                {filter.label}
                                <span aria-hidden="true"> ×</span>
                            </SofaToggleChip>
                        ))}
                        <button
                            type="button"
                            className="poph-inbox-filters__clear"
                            onClick={clearPopoverFilters}
                        >
                            {t("inbox.clearFilterShort")}
                        </button>
                    </div>
                )}
                <div
                    className="poph-inbox-tabs"
                    role="tablist"
                    aria-label={t("inbox.scopeLabel")}
                >
                    {scopeTabs.map((tab) => (
                        <button
                            key={tab.id}
                            type="button"
                            role="tab"
                            aria-selected={filters.scope === tab.id}
                            className={
                                filters.scope === tab.id
                                    ? "poph-inbox-tab poph-inbox-tab--active"
                                    : "poph-inbox-tab"
                            }
                            onClick={() => update({ scope: tab.id, status: "all" })}
                        >
                            <span className="poph-inbox-tab__long">{tab.label}</span>
                            <span className="poph-inbox-tab__short">{tab.short}</span>
                            <span
                                className={
                                    tab.queue === true
                                        ? "poph-inbox-tab__count poph-inbox-tab__count--queue"
                                        : "poph-inbox-tab__count"
                                }
                            >
                                {tab.count}
                            </span>
                        </button>
                    ))}
                </div>
            </header>

            {actionError !== null && (
                <p className="poph-inbox-error" role="alert">
                    {actionError}
                </p>
            )}

            <div className="poph-inbox-body">
                {list.loading ? (
                    <InboxListSkeleton />
                ) : forbidden ? (
                    <InboxDenied onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox`)} />
                ) : list.error !== null && list.items.length === 0 ? (
                    <InboxError error={list.error} onRetry={list.reload} onBack={goHome} />
                ) : emptyList ? (
                    <InboxEmpty
                        variant={filters.scope === "mine" ? "mine" : "filtered"}
                        onAction={
                            filters.scope === "mine" || filtered ? emptyAction : undefined
                        }
                    />
                ) : (
                    <>
                        <div
                            className="poph-inbox-listwrap"
                            tabIndex={0}
                            aria-label={t("inbox.pageTitle")}
                            onKeyDown={onKeyDown}
                        >
                            {groups === null ? (
                                renderItems(list.items)
                            ) : (
                                <>
                                    {groups.queue.length > 0 && (
                                        <section
                                            className="poph-inbox-group"
                                            aria-label={t("inbox.groupWaiting")}
                                        >
                                            <SofaSectionHeader
                                                title={t("inbox.groupWaiting")}
                                                actions={
                                                    <SofaCountChip className="poph-inbox-group__count poph-inbox-group__count--queue">
                                                        {groups.queue.length}
                                                    </SofaCountChip>
                                                }
                                            />
                                            {renderItems(groups.queue)}
                                        </section>
                                    )}
                                    {groups.active.length > 0 && (
                                        <section
                                            className="poph-inbox-group"
                                            aria-label={t("inbox.groupServing")}
                                        >
                                            <SofaSectionHeader
                                                title={t("inbox.groupServing")}
                                                actions={
                                                    <SofaCountChip className="poph-inbox-group__count">
                                                        {groups.active.length}
                                                    </SofaCountChip>
                                                }
                                            />
                                            {renderItems(groups.active)}
                                        </section>
                                    )}
                                </>
                            )}
                        </div>
                        {groups !== null && (
                            <button
                                type="button"
                                className="poph-inbox-closedlink"
                                onClick={() => update({ status: "closed", scope: "all" })}
                            >
                                {t("inbox.closedToday", { count: groups.closedToday.length })}{" "}
                                <span aria-hidden="true">›</span>
                            </button>
                        )}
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

            {mobile && (
                <InboxFilterDrawer
                    open={filterOpen}
                    onClose={() => setFilterOpen(false)}
                    filters={filters}
                    channelOptions={channelOptions}
                    departmentOptions={departmentOptions}
                    statusOptions={statusOptions}
                    onChange={update}
                    onClear={clearPopoverFilters}
                />
            )}
        </section>
    );
}
