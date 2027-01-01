import {
    useCallback,
    useEffect,
    useMemo,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { useMatch, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
    IconPlus,
    SofaButton,
    SofaFilterSelect,
    SofaFilterToggle,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    assignConversation,
    closeConversation,
    handbackConversation,
    reopenConversation,
    takeoverConversation,
} from "../../api/conversation";
import type { InboxConversation } from "../../api/inbox";
import { useAffordance } from "../../assistant";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_READ_UPDATED,
    ORG_EVENT_TURN_FINISHED,
    ORG_EVENT_TURN_STARTED,
    parseAgentAvatarEvent,
    parseAvatarEvent,
    type OrgEvent,
} from "../../api/events";
import { invalidateAgentAvatar } from "../../api/agentAvatars";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { ConversationAssignDialog } from "../../components/inbox/ConversationAssignDialog";
import { ConversationContextMenu } from "../../components/inbox/ConversationContextMenu";
import { ActiveContactModal } from "../../components/contacts/activeContact";
import { actorIdForUserId } from "../../components/internal/internalData";
import { conversationMenuActions, type ConversationMenuActionId } from "../../components/inbox/conversationMenu";
import {
    conversationAbilities,
    conversationActionErrorKey,
} from "../../components/inbox/conversationData";
import { InboxConvItem } from "../../components/inbox/InboxConvItem";
import { InboxFilterDrawer } from "../../components/inbox/InboxFilterDrawer";
import { InboxListHeader } from "../../components/inbox/InboxListHeader";
import { InboxMobileBar } from "../../components/inbox/InboxMobileBar";
import { InternalConversationList } from "../../components/inbox/InternalConversationList";
import {
    InboxDenied,
    InboxError,
    InboxFeedBanner,
    InboxListSkeleton,
    InboxWelcome,
    ListNoResults,
} from "../../components/inbox/InboxStates";
import { ListEmptyState } from "../../components/inbox/ListEmptyState";
import { IconInbox } from "../../components/shell/icons";
import { useIsMobile } from "../../components/inbox/responsive";
import { InstallBanner } from "../../components/pwa/PwaBanners";
import { NotificationPrompt } from "../../components/notifications/NotificationPrompt";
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
    useInboxWhatsappNumbers,
    viaNumberFor,
    type InboxFilters,
    type InboxScope,
    type InboxStatus,
} from "../../components/inbox/inboxData";
import "../../styles/inbox.css";

const TURN_START_EVENTS = new Set([ORG_EVENT_TURN_STARTED, "turn.streaming", "turn.created"]);
const TURN_END_EVENTS = new Set([
    "turn.ended",
    ORG_EVENT_TURN_FINISHED,
    "turn.done",
    "turn.failed",
]);
const CLOCK_TICK_MS = 30_000;
const TURN_TYPING_TTL_MS = 5 * 60_000;

function streamingConversations(events: OrgEvent[], now: number): Set<string> {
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
            const created = event.data["created_at"];
            const expired =
                typeof created === "number" &&
                Number.isFinite(created) &&
                now - created > TURN_TYPING_TTL_MS;
            if (expired) streaming.delete(conversationId);
            else streaming.add(conversationId);
        } else if (TURN_END_EVENTS.has(event.kind)) {
            streaming.delete(conversationId);
        }
    }
    return streaming;
}

function conversationPath(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`;
}

function inboxScopeFromParam(value: string | null): InboxScope {
    switch (value) {
        case "queue":
        case "mine":
        case "ai":
        case "closed":
            return value;
        default:
            return "all";
    }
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
    const { session, canWrite, canAdmin } = useSession();
    const mobile = useIsMobile();
    const org = session?.orgs.find((item) => item.id === orgId);
    const orgName = org?.name ?? "";
    const accountName = session?.user?.display_name ?? "";
    const departments = useInboxDepartments(orgId);
    const whatsappNumbers = useInboxWhatsappNumbers(orgId);
    const [searchParams, setSearchParams] = useSearchParams();
    const urlDepartment = searchParams.get("department") || "all";
    const urlScope = inboxScopeFromParam(searchParams.get("scope"));
    const [filters, setFilters] = useState<InboxFilters>(() => ({
        ...EMPTY_INBOX_FILTERS,
        department: searchParams.get("department") || "all",
        scope: inboxScopeFromParam(searchParams.get("scope")),
    }));
    const [filterOpen, setFilterOpen] = useState(false);
    const [startOpen, setStartOpen] = useState(false);
    const [assumingId, setAssumingId] = useState<string | null>(null);
    const [actionError, setActionError] = useState<string | null>(null);
    const [cursorId, setCursorId] = useState<string | null>(null);
    const [menuTarget, setMenuTarget] = useState<{
        conversation: InboxConversation;
        x: number;
        y: number;
        element: HTMLElement;
    } | null>(null);
    const [assignTarget, setAssignTarget] = useState<InboxConversation | null>(null);
    const [assignBusy, setAssignBusy] = useState(false);
    const [assignError, setAssignError] = useState<string | null>(null);
    const list = useInboxConversations(orgId, filters);
    const conversationMatch = useMatch("/orgs/:orgId/inbox/:conversationId");
    const matchedId = conversationMatch?.params.conversationId ?? null;
    const selectedId = matchedId === "internal" ? null : matchedId;
    const feed = useOrgEvents(orgId, {
        actorId: session?.user?.id ?? null,
        loadUnread: false,
    });
    const processedEvent = useRef(0);
    const refreshTimer = useRef<number | undefined>(undefined);
    const refreshList = list.refresh;
    const applyListAvatar = list.applyAvatar;
    const applyListEvent = list.applyEvent;
    const applyListAgentAvatar = list.applyAgentAvatar;
    const eventActorId = session?.user?.id ?? null;
    useEffect(() => {
        const fresh = feed.events.filter((event) => event.id > processedEvent.current);
        if (fresh.length === 0) return;
        processedEvent.current = fresh[fresh.length - 1]?.id ?? processedEvent.current;
        for (const event of fresh) {
            const avatar = parseAvatarEvent(event);
            if (avatar !== null) {
                applyListAvatar(avatar.conversationId, avatar.kind, avatar.version);
            }
            const agentAvatar = parseAgentAvatarEvent(event);
            if (agentAvatar !== null) {
                invalidateAgentAvatar(orgId, agentAvatar.agentId);
                applyListAgentAvatar(
                    agentAvatar.agentId,
                    agentAvatar.avatarVersion,
                    agentAvatar.avatarBorderColor,
                );
            }
            applyListEvent(event, eventActorId);
        }
        const relevant = fresh.some(
            (event) =>
                event.kind === ORG_EVENT_MESSAGE_CREATED ||
                event.kind === ORG_EVENT_MESSAGE_UPDATED ||
                event.kind === ORG_EVENT_READ_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED ||
                event.kind === ORG_EVENT_CONVERSATION_UPDATED,
        );
        if (!relevant) return;
        if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        refreshTimer.current = globalThis.setTimeout(() => refreshList(), 200);
    }, [
        feed.events,
        refreshList,
        applyListAvatar,
        applyListAgentAvatar,
        applyListEvent,
        eventActorId,
        orgId,
    ]);
    useEffect(
        () => () => {
            if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        },
        [],
    );
    const openGeneration = feed.openGeneration;
    useEffect(() => {
        if (!openGeneration || openGeneration <= 1) return;
        refreshList();
    }, [openGeneration, refreshList]);

    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const [now, setNow] = useState(() => Date.now());
    useEffect(() => {
        const interval = globalThis.setInterval(() => setNow(Date.now()), CLOCK_TICK_MS);
        return () => globalThis.clearInterval(interval);
    }, []);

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
    const panelTitle = departmentActive
        ? (department?.name ?? t("inbox.pageTitle"))
        : t("inbox.pageTitle");
    const grouped =
        filters.scope === "all" &&
        filters.status === "all" &&
        filters.department === "all";
    const visibleItems =
        filters.scope === "mine"
            ? list.items.filter(
                  (item) =>
                      item.status !== "closed" &&
                      item.owner_type?.toLowerCase() !== "closed",
              )
            : list.items;
    const groups = grouped ? partitionInbox(visibleItems, actorId, now) : null;
    const navigable =
        groups === null
            ? visibleItems
            : [...groups.queue, ...groups.mine, ...groups.active];
    const navigableSignature = navigable.map((conversation) => conversation.id).join("|");

    const forbidden = list.error instanceof ApiError && list.error.status === 403;
    const filtered = hasActiveInboxFilters(filters);
    const popoverFilters = hasPopoverFilters(filters);
    const counts = inboxCounts(list.items, actorId, list.counts ?? undefined);
    const typing = useMemo(
        () => streamingConversations(feed.events, now),
        [feed.events, now],
    );
    const live = feed.status === "open";

    const syncFilterParams = (change: { department?: string; scope?: InboxScope }) => {
        const next = new URLSearchParams(searchParams);
        let changed = false;
        if (change.department !== undefined) {
            if (change.department === "all") {
                if (next.has("department")) {
                    next.delete("department");
                    changed = true;
                }
            } else if (next.get("department") !== change.department) {
                next.set("department", change.department);
                changed = true;
            }
        }
        if (change.scope !== undefined) {
            if (change.scope === "all") {
                if (next.has("scope")) {
                    next.delete("scope");
                    changed = true;
                }
            } else if (next.get("scope") !== change.scope) {
                next.set("scope", change.scope);
                changed = true;
            }
        }
        if (changed) setSearchParams(next, { replace: true });
    };

    const update = (change: Partial<InboxFilters>) => {
        setFilters((previous) => ({ ...previous, ...change }));
        syncFilterParams({ department: change.department, scope: change.scope });
    };

    const clearAllFilters = () => {
        setFilters(EMPTY_INBOX_FILTERS);
        syncFilterParams({ department: "all", scope: "all" });
    };

    const inboxIndexMatch = useMatch("/orgs/:orgId/inbox");
    const syncedDepartment = useRef(urlDepartment);
    useEffect(() => {
        if (syncedDepartment.current === urlDepartment) return;
        syncedDepartment.current = urlDepartment;
        if (inboxIndexMatch === null) return;
        setFilters((previous) =>
            previous.department === urlDepartment
                ? previous
                : { ...previous, department: urlDepartment },
        );
    }, [inboxIndexMatch, urlDepartment]);

    const syncedScope = useRef(urlScope);
    useEffect(() => {
        if (syncedScope.current === urlScope) return;
        syncedScope.current = urlScope;
        if (inboxIndexMatch === null) return;
        setFilters((previous) =>
            previous.scope === urlScope ? previous : { ...previous, scope: urlScope },
        );
    }, [inboxIndexMatch, urlScope]);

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

    const goChannels = () => navigate(`/orgs/${encodeURIComponent(orgId)}/channels`);
    const searchTerm = filters.search.trim();
    const closedView = filters.status === "closed" || filters.scope === "closed";
    const searchOrFilterEmpty =
        searchTerm !== "" ||
        filters.channel !== "all" ||
        filters.unread ||
        (filters.status !== "all" && filters.status !== "closed");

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

    const abilities = conversationAbilities(session?.role ?? null, canWrite);

    const openConversationMenu = useCallback(
        (
            conversation: InboxConversation,
            point: { x: number; y: number },
            element: HTMLElement,
        ): boolean => {
            const available = conversationMenuActions(conversation, abilities, actorId);
            if (available.length === 0) return false;
            setMenuTarget({ conversation, x: point.x, y: point.y, element });
            return true;
        },
        [abilities, actorId],
    );

    const runMenuAction = useCallback(
        async (id: ConversationMenuActionId, conversation: InboxConversation) => {
            if (id === "assign") {
                setAssignError(null);
                setAssignTarget(conversation);
                return;
            }
            if (id === "takeover") {
                await assume(conversation.id);
                return;
            }
            setActionError(null);
            try {
                if (id === "handback") {
                    await handbackConversation(orgId, conversation.id);
                } else if (id === "unassign") {
                    await assignConversation(orgId, conversation.id, null);
                } else if (id === "close") {
                    await closeConversation(orgId, conversation.id, conversation.version);
                } else if (id === "reopen") {
                    await reopenConversation(orgId, conversation.id, conversation.version);
                }
                list.reload();
            } catch (failure) {
                setActionError(t(conversationActionErrorKey(failure)));
            }
        },
        [assume, list, orgId, t],
    );

    const submitAssign = useCallback(
        async (actor: string | null) => {
            if (assignTarget === null) return;
            setAssignBusy(true);
            setAssignError(null);
            try {
                await assignConversation(orgId, assignTarget.id, actor);
                setAssignTarget(null);
                list.reload();
            } catch {
                setAssignError(t("conversation.actionFailed"));
            } finally {
                setAssignBusy(false);
            }
        },
        [assignTarget, list, orgId, t],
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
        attention?: boolean;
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
                    attention: true,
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
            case "closed":
                return {
                    id,
                    label: t("inbox.presetClosed"),
                    short: t("inbox.presetClosedShort"),
                    count: counts.closed,
                };
        }
    };
    const scopeOrder: InboxScope[] = mobile
        ? ["mine", "queue", "all", "ai", "closed"]
        : ["all", "queue", "mine", "ai", "closed"];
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
        onClick: clearAllFilters,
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
        label: panelTitle,
        items: [],
        total: visibleItems.length,
        visible: !list.loading && list.error === null && visibleItems.length > 0,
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
                    viaNumber={viaNumberFor(conversation, whatsappNumbers)}
                    selected={selectedId === conversation.id}
                    keyboardActive={cursorId === conversation.id}
                    typing={typing.has(conversation.id)}
                    assuming={assumingId === conversation.id}
                    onAssume={
                        canWrite
                            ? (item) => void assume(item.id)
                            : undefined
                    }
                    onContextMenu={openConversationMenu}
                />
            ))}
        </ul>
    );

    const renderGroup = (
        id: "queue" | "mine" | "active",
        title: string,
        items: typeof navigable,
    ) =>
        items.length === 0 ? null : (
            <section
                className={`poph-inbox-group poph-inbox-group--${id}`}
                aria-label={title}
            >
                <h2 className="poph-inbox-group__head">
                    <span className="poph-inbox-group__title">{title}</span>
                    <span className="poph-inbox-group__count">{items.length}</span>
                </h2>
                {renderItems(items)}
            </section>
        );

    const renderTabEmpty = (
        title: string,
        description: string,
        action?: { label: string; onClick: () => void },
    ) => (
        <ListEmptyState
            tone="welcome"
            icon={<IconInbox size={26} strokeWidth={1.5} />}
            title={title}
            description={description}
            action={action}
        />
    );

    const emptyList =
        visibleItems.length === 0 ||
        (groups !== null &&
            groups.queue.length === 0 &&
            groups.mine.length === 0 &&
            groups.active.length === 0 &&
            groups.closedToday.length === 0);

    return (
        <section className="poph-inbox">
            {mobile && (
                <InboxMobileBar orgId={orgId} orgName={orgName} accountName={accountName} />
            )}
            <InboxFeedBanner status={feed.status} onReconnect={feed.reconnect} />
            {mobile && <InstallBanner />}
            {mobile && <NotificationPrompt orgId={orgId} variant="strip" />}
            <InboxListHeader
                title={panelTitle}
                seal={
                    departmentActive
                        ? (department?.name ?? "?").trim().charAt(0).toUpperCase()
                        : undefined
                }
                sealId={departmentActive ? department?.id : undefined}
                back={
                    departmentActive
                        ? {
                              label: t("inbox.backAllDepartments"),
                              onClick: () => update({ department: "all" }),
                          }
                        : undefined
                }
                action={
                    canWrite ? (
                        <SofaIconButton
                            className="poph-inbox-head__new"
                            label={t("inbox.newConversation")}
                            size={28}
                            onClick={() => setStartOpen(true)}
                        >
                            <IconPlus size={16} />
                        </SofaIconButton>
                    ) : undefined
                }
                live={live}
                search={filters.search}
                onSearch={(search) => update({ search })}
                searchLabel={t("inbox.searchLabel")}
                searchPlaceholder={t("inbox.searchPlaceholder")}
                clearLabel={t("inbox.clearFilters")}
                mobile={mobile}
                filterOpen={filterOpen}
                onFilterOpenChange={setFilterOpen}
                filtersActive={popoverFilters}
                filterPanel={
                    <>
                        <SofaFilterSelect
                            label={t("inbox.filterChannel")}
                            value={filters.channel}
                            onChange={(channel) => update({ channel })}
                            options={channelOptions}
                        />
                        <SofaFilterSelect
                            label={t("inbox.filterDepartment")}
                            value={filters.department}
                            onChange={(departmentId) => update({ department: departmentId })}
                            options={departmentOptions}
                        />
                        <SofaFilterSelect
                            label={t("inbox.filterStatus")}
                            value={filters.status}
                            onChange={(status) => update({ status: status as InboxStatus })}
                            options={statusOptions}
                        />
                        <SofaFilterToggle
                            label={t("inbox.filterUnread")}
                            pressed={filters.unread}
                            onChange={(unread) => update({ unread })}
                        />
                    </>
                }
                activeFilters={activeFilters}
                onClearFilters={clearPopoverFilters}
                tabsLabel={t("inbox.scopeLabel")}
                tabs={scopeTabs}
                tab={filters.scope}
                onTab={(scope) => update({ scope, status: "all" })}
            />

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
                    searchOrFilterEmpty ? (
                        <ListNoResults
                            title={t("inbox.emptyFilteredTitle")}
                            description={
                                searchTerm === ""
                                    ? t("inbox.emptyFilteredDescription")
                                    : t("inbox.emptyFilteredSearch", { query: searchTerm })
                            }
                            clearLabel={t("inbox.clearFilters")}
                            onClear={clearAllFilters}
                        />
                    ) : closedView ? (
                        renderTabEmpty(
                            t("inbox.emptyClosedTitle"),
                            t("inbox.emptyClosedDescription"),
                            {
                                label: t("inbox.emptyClosedAction"),
                                onClick: () => update({ scope: "all", status: "all" }),
                            },
                        )
                    ) : filters.scope === "mine" ? (
                        renderTabEmpty(t("inbox.emptyTitle"), t("inbox.emptyDescription"), {
                            label: t("inbox.emptyAction"),
                            onClick: () => update({ scope: "queue" }),
                        })
                    ) : filters.scope === "queue" ? (
                        renderTabEmpty(
                            t("inbox.emptyQueueTitle"),
                            t("inbox.emptyQueueDescription"),
                            {
                                label: t("inbox.emptySeeAllAction"),
                                onClick: () => update({ scope: "all" }),
                            },
                        )
                    ) : filters.scope === "ai" ? (
                        renderTabEmpty(t("inbox.emptyAiTitle"), t("inbox.emptyAiDescription"), {
                            label: t("inbox.emptySeeAllAction"),
                            onClick: () => update({ scope: "all" }),
                        })
                    ) : (
                        <InboxWelcome onSeeChannels={canAdmin ? goChannels : undefined} />
                    )
                ) : (
                    <>
                        <div
                            className="poph-inbox-listwrap"
                            tabIndex={0}
                            aria-label={panelTitle}
                            onKeyDown={onKeyDown}
                        >
                            {groups === null ? (
                                renderItems(visibleItems)
                            ) : (
                                <>
                                    {renderGroup("queue", t("inbox.groupWaiting"), groups.queue)}
                                    {renderGroup("mine", t("inbox.groupMine"), groups.mine)}
                                    {renderGroup("active", t("inbox.groupServing"), groups.active)}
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

            <ConversationContextMenu
                open={menuTarget !== null}
                x={menuTarget?.x ?? 0}
                y={menuTarget?.y ?? 0}
                label={t("inbox.contextActions")}
                actions={
                    menuTarget === null
                        ? []
                        : conversationMenuActions(menuTarget.conversation, abilities, actorId)
                }
                returnFocusTo={menuTarget?.element ?? null}
                onAction={(id) => {
                    if (menuTarget !== null) void runMenuAction(id, menuTarget.conversation);
                }}
                onClose={() => setMenuTarget(null)}
            />

            {assignTarget !== null && (
                <ConversationAssignDialog
                    open
                    onOpenChange={(open) => {
                        if (!open) setAssignTarget(null);
                    }}
                    orgId={orgId}
                    conversation={assignTarget}
                    abilities={abilities}
                    actorId={actorId}
                    busy={assignBusy}
                    error={assignError}
                    onAssign={(actor) => void submitAssign(actor)}
                />
            )}

            <ActiveContactModal
                orgId={orgId}
                open={startOpen}
                onOpenChange={setStartOpen}
                canConfigureChannels={canAdmin}
                currentActorId={actorId === null ? null : actorIdForUserId(actorId)}
            />
        </section>
    );
}
