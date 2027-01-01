import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FlatList, Pressable, RefreshControl, View } from "react-native";
import { useLocalSearchParams, useRouter } from "expo-router";
import { ApiError } from "@console/api/client";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    ORG_EVENT_MESSAGE_UPDATED,
    ORG_EVENT_READ_UPDATED,
    parseAgentAvatarEvent,
    parseAvatarEvent,
    type OrgEvent,
} from "@console/api/events";
import type { InboxConversation } from "@console/api/inbox";
import type { Department } from "@console/api/structure";
import type { ActiveContactOpenSuccess } from "@console/contacts/activeContactState";
import { useI18n } from "../../i18n";
import {
    IconBuilding,
    IconChevronDown,
    IconChevronLeft,
    IconChevronRight,
    IconClose,
    IconMessage,
    IconPlus,
    IconRefresh,
    IconSearch,
    IconSliders,
    IconUser,
} from "../../icons";
import { useOrgEventsContext } from "../../shell/OrgEventsProvider";
import {
    conversationPath,
    internalConversationPath,
} from "../../shell/routes";
import { useSession } from "../../session";
import { controlBackground, radii, spacing, useTheme } from "../../theme";
import { AppText, Button, DepartmentSeal, IconButton, TextField } from "../../ui";
import { NewConversationSheet } from "../activeContact/NewConversationSheet";
import { useActiveContactCapability } from "../contacts/contactsCapability";
import { ConversationRow } from "./ConversationRow";
import { DepartmentSheet } from "./DepartmentSheet";
import { FilterSheet } from "./FilterSheet";
import {
    InboxEmptyPanel,
    InboxErrorPanel,
    InboxListSkeleton,
    InboxNoResultsPanel,
} from "./InboxStates";
import { ScopeTabs, type ScopeTab } from "./ScopeTabs";
import {
    EMPTY_INBOX_FILTERS,
    INBOX_PAGE_LIMIT,
    INBOX_SCOPE_ORDER,
    channelKey,
    inboxCounts,
    inboxScopeFromParam,
    memberLineOwnerId,
    partitionInbox,
    viaNumberFor,
    useDepartmentCounts,
    useInboxConversations,
    useInboxDepartments,
    useInboxWhatsappNumbers,
    useOrgPeople,
    type InboxFilters,
    type InboxScope,
    type InboxStatus,
} from "./inboxData";

const CLOCK_TICK_MS = 30_000;

type RowItem =
    | {
          type: "group";
          key: string;
          id: "queue" | "mine" | "active";
          title: string;
          count: number;
      }
    | {
          type: "conversation";
          key: string;
          conversation: InboxConversation;
      };

type ActiveFilter = {
    id: string;
    label: string;
    remove: () => void;
};

export type InboxListScreenProps = {
    orgId: string;
};

function paramText(value: string | string[] | undefined): string {
    if (Array.isArray(value)) return value[0] ?? "";
    return value ?? "";
}

export function InboxListScreen({ orgId }: InboxListScreenProps) {
    const params = useLocalSearchParams<{
        scope?: string | string[];
        department?: string | string[];
    }>();
    const router = useRouter();
    const { translate: t, locale } = useI18n();
    const { tokens, mode, fontFamilies } = useTheme();
    const { session, canWrite } = useSession();
    const orgEvents = useOrgEventsContext();
    const departmentFromUrl = paramText(params.department).trim() || "all";
    const scopeFromUrl = inboxScopeFromParam(paramText(params.scope).trim() || null);
    const [filters, setFilters] = useState<InboxFilters>(() => ({
        ...EMPTY_INBOX_FILTERS,
        department: departmentFromUrl,
        scope: scopeFromUrl,
    }));
    const filtersRef = useRef(filters);
    filtersRef.current = filters;
    const syncedDepartment = useRef(departmentFromUrl);
    const syncedScope = useRef(scopeFromUrl);
    const [filterOpen, setFilterOpen] = useState(false);
    const [departmentOpen, setDepartmentOpen] = useState(false);
    const [newConversationOpen, setNewConversationOpen] = useState(false);
    const [refreshing, setRefreshing] = useState(false);
    const [now, setNow] = useState(() => Date.now());
    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const list = useInboxConversations(orgId, filters);
    const departments = useInboxDepartments(orgId);
    const whatsappNumbers = useInboxWhatsappNumbers(orgId);
    const departmentCountsState = useDepartmentCounts(orgId);
    const refreshDepartmentCounts = departmentCountsState.refresh;
    const departmentCounts = departmentCountsState.counts;
    const hasMemberLine = useMemo(
        () => list.items.some((item) => memberLineOwnerId(item) !== null),
        [list.items],
    );
    const people = useOrgPeople(orgId, hasMemberLine || newConversationOpen);
    const activeContactAvailable = useActiveContactCapability(
        orgId,
        newConversationOpen,
    );

    const syncFilterParams = useCallback(
        (change: { scope?: InboxScope; department?: string }) => {
            const scope = change.scope ?? filtersRef.current.scope;
            const department = change.department ?? filtersRef.current.department;
            if (change.scope !== undefined) syncedScope.current = change.scope;
            if (change.department !== undefined) syncedDepartment.current = change.department;
            router.setParams({
                scope: scope === "all" ? undefined : scope,
                department: department === "all" ? undefined : department,
            });
        },
        [router],
    );

    const update = useCallback(
        (change: Partial<InboxFilters>) => {
            const next = { ...filtersRef.current, ...change };
            filtersRef.current = next;
            setFilters(next);
            if (change.scope !== undefined || change.department !== undefined) {
                syncFilterParams({ scope: change.scope, department: change.department });
            }
        },
        [syncFilterParams],
    );

    const clearAllFilters = useCallback(() => {
        filtersRef.current = EMPTY_INBOX_FILTERS;
        setFilters(EMPTY_INBOX_FILTERS);
        syncFilterParams({ scope: "all", department: "all" });
    }, [syncFilterParams]);

    const clearPopoverFilters = useCallback(() => {
        update({ channel: "all", department: "all", status: "all", unread: false });
    }, [update]);

    useEffect(() => {
        if (syncedDepartment.current === departmentFromUrl) return;
        syncedDepartment.current = departmentFromUrl;
        if (filtersRef.current.department === departmentFromUrl) return;
        const next = { ...filtersRef.current, department: departmentFromUrl };
        filtersRef.current = next;
        setFilters(next);
    }, [departmentFromUrl]);

    useEffect(() => {
        if (syncedScope.current === scopeFromUrl) return;
        syncedScope.current = scopeFromUrl;
        if (filtersRef.current.scope === scopeFromUrl) return;
        const next = { ...filtersRef.current, scope: scopeFromUrl };
        filtersRef.current = next;
        setFilters(next);
    }, [scopeFromUrl]);

    useEffect(() => {
        const interval = globalThis.setInterval(() => setNow(Date.now()), CLOCK_TICK_MS);
        return () => globalThis.clearInterval(interval);
    }, []);

    const processedEvent = useRef(0);
    const refreshTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const refreshList = list.refresh;
    const applyListEvent = list.applyEvent;
    const applyListAvatar = list.applyAvatar;
    const applyListAgentAvatar = list.applyAgentAvatar;

    useEffect(() => {
        const fresh = orgEvents.events.filter((event) => event.id > processedEvent.current);
        if (fresh.length === 0) return;
        processedEvent.current = fresh[fresh.length - 1]?.id ?? processedEvent.current;
        for (const event of fresh) {
            const avatar = parseAvatarEvent(event);
            if (avatar !== null) {
                applyListAvatar(avatar.conversationId, avatar.kind, avatar.version);
            }
            const agentAvatar = parseAgentAvatarEvent(event);
            if (agentAvatar !== null) {
                applyListAgentAvatar(
                    agentAvatar.agentId,
                    agentAvatar.avatarVersion,
                    agentAvatar.avatarBorderColor,
                );
            }
            applyListEvent(event, actorId);
        }
        const relevant = fresh.some(
            (event: OrgEvent) =>
                event.kind === ORG_EVENT_MESSAGE_CREATED ||
                event.kind === ORG_EVENT_MESSAGE_UPDATED ||
                event.kind === ORG_EVENT_READ_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED ||
                event.kind === ORG_EVENT_CONVERSATION_UPDATED,
        );
        if (!relevant) return;
        if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        refreshTimer.current = globalThis.setTimeout(() => {
            refreshTimer.current = undefined;
            void refreshList();
            refreshDepartmentCounts();
        }, 200);
    }, [
        orgEvents.events,
        actorId,
        refreshList,
        applyListEvent,
        applyListAvatar,
        applyListAgentAvatar,
        refreshDepartmentCounts,
    ]);

    useEffect(
        () => () => {
            if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        },
        [],
    );

    const openGeneration = orgEvents.openGeneration;
    useEffect(() => {
        if (openGeneration <= 1) return;
        void refreshList();
        refreshDepartmentCounts();
    }, [openGeneration, refreshList, refreshDepartmentCounts]);

    const handleRefresh = useCallback(async () => {
        setRefreshing(true);
        try {
            await refreshList();
            refreshDepartmentCounts();
        } finally {
            setRefreshing(false);
        }
    }, [refreshList, refreshDepartmentCounts]);

    const departmentNames = useMemo(() => {
        const names = new Map<string, string>();
        for (const department of departments) names.set(department.id, department.name);
        return names;
    }, [departments]);

    const department: Department | undefined =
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
    const visibleItems = useMemo(
        () =>
            filters.scope === "mine"
                ? list.items.filter(
                      (item) =>
                          item.status !== "closed" &&
                          item.owner_type?.toLowerCase() !== "closed",
                  )
                : list.items,
        [filters.scope, list.items],
    );
    const groups = useMemo(
        () => (grouped ? partitionInbox([...visibleItems], actorId, now) : null),
        [grouped, visibleItems, actorId, now],
    );
    const forbidden = list.error instanceof ApiError && list.error.status === 403;
    const counts = inboxCounts(list.items, actorId, list.counts ?? undefined);
    const searchTerm = filters.search.trim();
    const closedView = filters.status === "closed" || filters.scope === "closed";
    const searchOrFilterEmpty =
        searchTerm !== "" ||
        filters.channel !== "all" ||
        filters.unread ||
        (filters.status !== "all" && filters.status !== "closed");
    const emptyList =
        visibleItems.length === 0 ||
        (groups !== null &&
            groups.queue.length === 0 &&
            groups.mine.length === 0 &&
            groups.active.length === 0 &&
            groups.closedToday.length === 0);

    const scopeTabs = useMemo<ScopeTab[]>(() => {
        return INBOX_SCOPE_ORDER.map((id) => {
            switch (id) {
                case "queue":
                    return {
                        id,
                        label: t("inbox.presetQueueShort"),
                        count: counts.queue,
                        attention: true,
                    };
                case "mine":
                    return { id, label: t("inbox.scopeMine"), count: counts.mine };
                case "all":
                    return { id, label: t("inbox.presetAllShort"), count: counts.all };
                case "ai":
                    return { id, label: t("inbox.presetAiShort"), count: counts.ai };
                case "closed":
                    return { id, label: t("inbox.presetClosedShort"), count: counts.closed };
            }
        });
    }, [counts.all, counts.queue, counts.mine, counts.ai, counts.closed, locale, t]);

    const statusLabels: Record<InboxStatus, string> = {
        all: t("inbox.filterStatusAll"),
        open: t("inbox.filterStatusOpen"),
        transferred: t("inbox.filterStatusTransferred"),
        closed: t("inbox.filterStatusClosed"),
    };
    const activeFilters: ActiveFilter[] = [];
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
        activeFilters.push({
            id: "status",
            label: `${t("inbox.filterStatus")}: ${statusLabels[filters.status]}`,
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
    const filtersActive =
        filters.channel !== "all" ||
        filters.department !== "all" ||
        filters.status !== "all" ||
        filters.unread;

    const openConversation = useCallback(
        (conversation: InboxConversation) => {
            router.push(
                `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(
                    conversation.id,
                )}`,
            );
        },
        [orgId, router],
    );

    const openNewConversation = useCallback(
        (opened: ActiveContactOpenSuccess) => {
            if (opened.kind === "internal") {
                router.push(internalConversationPath(orgId, opened.conversationId));
                return;
            }
            router.push(
                conversationPath(orgId, opened.conversationId, opened.personal),
            );
        },
        [orgId, router],
    );

    const rows = useMemo<RowItem[]>(() => {
        if (groups === null) {
            return visibleItems.map((conversation) => ({
                type: "conversation",
                key: conversation.id,
                conversation,
            }));
        }
        const out: RowItem[] = [];
        const addGroup = (
            id: "queue" | "mine" | "active",
            title: string,
            items: InboxConversation[],
        ) => {
            if (items.length === 0) return;
            out.push({ type: "group", key: `group-${id}`, id, title, count: items.length });
            for (const conversation of items) {
                out.push({ type: "conversation", key: conversation.id, conversation });
            }
        };
        addGroup("queue", t("inbox.groupWaiting"), groups.queue);
        addGroup("mine", t("inbox.groupMine"), groups.mine);
        addGroup("active", t("inbox.groupServing"), groups.active);
        return out;
    }, [groups, visibleItems, locale, t]);

    const renderEmpty = () => {
        if (searchOrFilterEmpty) {
            return (
                <InboxNoResultsPanel
                    title={t("inbox.emptyFilteredTitle")}
                    description={
                        searchTerm === ""
                            ? t("inbox.emptyFilteredDescription")
                            : t("inbox.emptyFilteredSearch", { query: searchTerm })
                    }
                    clearLabel={t("inbox.clearFilters")}
                    onClear={clearAllFilters}
                />
            );
        }
        if (closedView) {
            return (
                <InboxEmptyPanel
                    testID="inbox-empty"
                    icon={<IconMessage size={24} />}
                    title={t("inbox.emptyClosedTitle")}
                    description={t("inbox.emptyClosedDescription")}
                    actionLabel={t("inbox.emptyClosedAction")}
                    onAction={() => update({ scope: "all", status: "all" })}
                />
            );
        }
        if (filters.scope === "mine") {
            return (
                <InboxEmptyPanel
                    testID="inbox-empty"
                    icon={<IconUser size={20} />}
                    title={t("inbox.emptyTitle")}
                    description={t("inbox.emptyDescription")}
                    actionLabel={t("inbox.emptyAction")}
                    onAction={() => update({ scope: "queue" })}
                />
            );
        }
        if (filters.scope === "queue") {
            return (
                <InboxEmptyPanel
                    testID="inbox-empty"
                    icon={<IconMessage size={24} />}
                    title={t("inbox.emptyQueueTitle")}
                    description={t("inbox.emptyQueueDescription")}
                    actionLabel={t("inbox.emptySeeAllAction")}
                    onAction={() => update({ scope: "all" })}
                />
            );
        }
        if (filters.scope === "ai") {
            return (
                <InboxEmptyPanel
                    testID="inbox-empty"
                    icon={<IconMessage size={24} />}
                    title={t("inbox.emptyAiTitle")}
                    description={t("inbox.emptyAiDescription")}
                    actionLabel={t("inbox.emptySeeAllAction")}
                    onAction={() => update({ scope: "all" })}
                />
            );
        }
        return (
            <InboxEmptyPanel
                testID="inbox-empty"
                icon={<IconMessage size={26} />}
                title={t("inbox.welcomeTitle")}
                description={t("inbox.welcomeDescription")}
            />
        );
    };

    const renderItem = ({ item }: { item: RowItem }) => {
        if (item.type === "group") {
            return (
                <View
                    testID={`inbox-group-${item.id}`}
                    accessibilityRole="header"
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                        paddingHorizontal: spacing.xl,
                        paddingTop: spacing.lg,
                        paddingBottom: spacing.sm,
                    }}
                >
                    <AppText variant="labelCaps" tone="muted">
                        {item.title}
                    </AppText>
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 10, lineHeight: 14 }}
                    >
                        {item.count}
                    </AppText>
                </View>
            );
        }
        const conversation = item.conversation;
        const departmentName =
            conversation.target_department_id === null
                ? undefined
                : departmentNames.get(conversation.target_department_id);
        return (
            <View style={{ paddingHorizontal: spacing.xl, paddingVertical: spacing.xs }}>
                <ConversationRow
                    orgId={orgId}
                    conversation={conversation}
                    actorId={actorId}
                    actorName={actorName}
                    departmentName={departmentName}
                    now={now}
                    viaNumber={viaNumberFor(conversation, whatsappNumbers)}
                    people={people}
                    onPress={openConversation}
                />
            </View>
        );
    };

    const listFooter =
        groups !== null || list.nextCursor !== null ? (
            <>
                {groups !== null && groups.closedToday.length > 0 ? (
                    <View style={{ paddingHorizontal: spacing.xl, paddingTop: spacing.md }}>
                        <Pressable
                            testID="inbox-closed-today"
                            accessibilityRole="button"
                            accessibilityLabel={t("inbox.closedToday", {
                                count: groups.closedToday.length,
                            })}
                            onPress={() => update({ status: "closed", scope: "all" })}
                            style={({ pressed }) => ({
                                minHeight: 44,
                                flexDirection: "row",
                                alignItems: "center",
                                justifyContent: "center",
                                gap: spacing.xs,
                                borderRadius: radii.button,
                                backgroundColor: controlBackground(
                                    "background",
                                    mode,
                                    pressed ? "active" : "rest",
                                ),
                            })}
                        >
                            <AppText variant="labelMd" tone="secondary">
                                {t("inbox.closedToday", { count: groups.closedToday.length })}
                            </AppText>
                            <IconChevronRight size={14} color={tokens.popTextMuted} />
                        </Pressable>
                    </View>
                ) : null}
                {list.nextCursor !== null ? (
                    <View
                        style={{
                            paddingHorizontal: spacing.xl,
                            paddingTop: spacing.lg,
                            alignItems: "center",
                        }}
                    >
                        <Button
                            testID="inbox-load-more"
                            variant="subtle"
                            size="sm"
                            loading={list.loadingMore}
                            onPress={list.loadMore}
                        >
                            {t("inbox.loadMore")}
                        </Button>
                    </View>
                ) : null}
            </>
        ) : undefined;

    return (
        <View testID="inbox-placeholder" style={{ flex: 1 }}>
            <View testID="inbox-screen" style={{ flex: 1, backgroundColor: tokens.popBg }}>
            <View
                style={{
                    gap: spacing.md,
                    paddingTop: spacing.md,
                    paddingBottom: spacing.sm,
                    backgroundColor: tokens.popBg,
                    borderBottomWidth: 1,
                    borderBottomColor: tokens.popLine,
                }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    {departmentActive && department !== undefined ? (
                        <DepartmentSeal
                            testID="inbox-title-seal"
                            id={department.id}
                            name={department.name}
                            size={28}
                            decorative
                        />
                    ) : null}
                    <AppText
                        testID="inbox-title"
                        variant="displaySm"
                        tone="primary"
                        accessibilityRole="header"
                        numberOfLines={1}
                        style={{ flex: 1 }}
                    >
                        {panelTitle}
                    </AppText>
                    {canWrite ? (
                        <IconButton
                            testID="inbox-new-conversation"
                            label={t("internal.newConversation")}
                            variant="ghost"
                            onPress={() => setNewConversationOpen(true)}
                        >
                            <IconPlus size={18} />
                        </IconButton>
                    ) : null}
                    <IconButton
                        testID="inbox-refresh"
                        label={t("inbox.refresh")}
                        variant="ghost"
                        onPress={() => {
                            void handleRefresh();
                        }}
                    >
                        <IconRefresh size={18} />
                    </IconButton>
                </View>
                <View style={{ paddingHorizontal: spacing.xl }}>
                    <TextField
                        testID="inbox-search"
                        inputTestID="inbox-search-input"
                        hideLabel
                        label={t("inbox.searchLabel")}
                        placeholder={t("inbox.searchPlaceholder")}
                        value={filters.search}
                        onChangeText={(search) => update({ search })}
                        leftIcon={<IconSearch size={16} />}
                        returnKeyType="search"
                        autoCapitalize="none"
                    />
                </View>
                {departmentActive ? (
                    <View style={{ paddingHorizontal: spacing.xl }}>
                        <Pressable
                            testID="inbox-back-all-departments"
                            accessibilityRole="button"
                            accessibilityLabel={t("inbox.backAllDepartments")}
                            onPress={() => update({ department: "all" })}
                            style={{
                                minHeight: 44,
                                alignSelf: "flex-start",
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.xs,
                            }}
                        >
                            <IconChevronLeft size={14} color={tokens.popTextSecondary} />
                            <AppText variant="labelMd" tone="secondary">
                                {t("inbox.backAllDepartments")}
                            </AppText>
                        </Pressable>
                    </View>
                ) : null}
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    <Pressable
                        testID="inbox-department-button"
                        accessibilityRole="button"
                        accessibilityLabel={`${t("inbox.filterDepartment")}: ${
                            departmentActive
                                ? (department?.name ?? t("inbox.allDepartments"))
                                : t("inbox.allDepartments")
                        }`}
                        onPress={() => setDepartmentOpen(true)}
                        style={({ pressed }) => ({
                            flex: 1,
                            minWidth: 0,
                            minHeight: 44,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.sm,
                            paddingHorizontal: spacing.lg,
                            borderRadius: radii.button,
                            backgroundColor: departmentActive
                                ? tokens.popAccentSoft
                                : controlBackground(
                                      "background",
                                      mode,
                                      pressed ? "active" : "rest",
                                  ),
                        })}
                    >
                        {departmentActive && department !== undefined ? (
                            <DepartmentSeal
                                id={department.id}
                                name={department.name}
                                size={22}
                                decorative
                            />
                        ) : (
                            <IconBuilding
                                size={16}
                                color={
                                    departmentActive
                                        ? tokens.popWarnText
                                        : tokens.popTextSecondary
                                }
                            />
                        )}
                        <AppText
                            variant="labelMd"
                            tone="primary"
                            numberOfLines={1}
                            style={{
                                flex: 1,
                                color: departmentActive
                                    ? tokens.popWarnText
                                    : tokens.popTextPrimary,
                            }}
                        >
                            {departmentActive
                                ? (department?.name ?? t("inbox.allDepartments"))
                                : t("inbox.allDepartments")}
                        </AppText>
                        <IconChevronDown
                            size={14}
                            color={
                                departmentActive ? tokens.popWarnText : tokens.popTextMuted
                            }
                        />
                    </Pressable>
                    <Button
                        testID="inbox-filter-button"
                        variant={filtersActive ? "secondary" : "subtle"}
                        size="sm"
                        icon={<IconSliders size={16} />}
                        accessibilityLabel={t("inbox.filters")}
                        onPress={() => setFilterOpen(true)}
                    >
                        {t("inbox.filters")}
                    </Button>
                </View>
                {activeFilters.length > 0 ? (
                    <View
                        style={{
                            flexDirection: "row",
                            flexWrap: "wrap",
                            alignItems: "center",
                            gap: spacing.xs,
                            paddingHorizontal: spacing.xl,
                        }}
                    >
                        {activeFilters.map((active) => (
                            <Pressable
                                key={active.id}
                                testID={`inbox-filter-chip-${active.id}`}
                                accessibilityRole="button"
                                accessibilityLabel={t("inbox.removeFilter", {
                                    label: active.label,
                                })}
                                onPress={active.remove}
                                hitSlop={8}
                                style={{
                                    minHeight: 32,
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.xs,
                                    paddingHorizontal: spacing.md,
                                    borderRadius: radii.full,
                                    backgroundColor: tokens.popAccentSoft,
                                }}
                            >
                                <AppText
                                    variant="bodySm"
                                    style={{
                                        color: tokens.popWarnText,
                                        fontFamily: fontFamilies.sansSemibold,
                                    }}
                                >
                                    {active.label}
                                </AppText>
                                <IconClose size={12} color={tokens.popWarnText} />
                            </Pressable>
                        ))}
                        <Pressable
                            testID="inbox-clear-filters"
                            accessibilityRole="button"
                            accessibilityLabel={t("inbox.clearFilterShort")}
                            onPress={clearPopoverFilters}
                            style={{
                                minHeight: 32,
                                justifyContent: "center",
                                paddingHorizontal: spacing.sm,
                            }}
                        >
                            <AppText variant="bodySm" tone="accentInk">
                                {t("inbox.clearFilterShort")}
                            </AppText>
                        </Pressable>
                    </View>
                ) : null}
                <View style={{ paddingHorizontal: spacing.xl }}>
                    <ScopeTabs
                        testID="inbox-scope-tabs"
                        label={t("inbox.scopeLabel")}
                        tabs={scopeTabs}
                        value={filters.scope}
                        onChange={(scope) => update({ scope, status: "all" })}
                    />
                </View>
            </View>
            <View style={{ flex: 1 }}>
                {list.loading ? (
                    <InboxListSkeleton />
                ) : forbidden ? (
                    <InboxErrorPanel
                        testID="inbox-denied"
                        title={t("inbox.deniedTitle")}
                        description={t("inbox.deniedDescription")}
                        retryLabel={t("inbox.deniedAction")}
                        onRetry={clearAllFilters}
                    />
                ) : list.error !== null && list.items.length === 0 ? (
                    <InboxErrorPanel
                        testID="inbox-error"
                        title={t("inbox.errorTitle")}
                        description={t("inbox.errorDescription")}
                        retryLabel={t("inbox.retry")}
                        onRetry={list.reload}
                    />
                ) : (
                    <FlatList
                        testID="inbox-list"
                        data={rows}
                        keyExtractor={(item) => item.key}
                        renderItem={renderItem}
                        ListEmptyComponent={emptyList ? renderEmpty() : undefined}
                        ListFooterComponent={listFooter}
                        contentContainerStyle={{
                            paddingTop: spacing.sm,
                            paddingBottom: spacing.xxl,
                            flexGrow: emptyList ? 1 : 0,
                        }}
                        initialNumToRender={INBOX_PAGE_LIMIT}
                        maxToRenderPerBatch={INBOX_PAGE_LIMIT}
                        keyboardShouldPersistTaps="handled"
                        refreshControl={
                            <RefreshControl
                                refreshing={refreshing}
                                onRefresh={() => {
                                    void handleRefresh();
                                }}
                                tintColor={tokens.popTextSecondary}
                                colors={[tokens.pophAccentInk]}
                                progressBackgroundColor={tokens.popSurfaceRaised}
                            />
                        }
                        onEndReached={() => {
                            if (!list.loadingMore && list.nextCursor !== null) {
                                list.loadMore();
                            }
                        }}
                        onEndReachedThreshold={0.5}
                        showsVerticalScrollIndicator={false}
                    />
                )}
            </View>
            <DepartmentSheet
                visible={departmentOpen}
                onClose={() => setDepartmentOpen(false)}
                departments={departments}
                counts={departmentCounts}
                selected={filters.department}
                onSelect={(departmentId) => update({ department: departmentId })}
            />
            <FilterSheet
                visible={filterOpen}
                onClose={() => setFilterOpen(false)}
                filters={filters}
                departments={departments}
                onChange={update}
                onClear={clearPopoverFilters}
            />
            <NewConversationSheet
                visible={newConversationOpen}
                orgId={orgId}
                onClose={() => setNewConversationOpen(false)}
                onOpened={openNewConversation}
                people={people}
                departments={departments}
                activeContactAvailable={activeContactAvailable}
            />
            </View>
        </View>
    );
}
