import { useMemo, useState } from "react";
import { FlatList, View } from "react-native";
import { useRouter } from "expo-router";
import { ApiError } from "@console/api/client";
import type { InboxConversation } from "@console/api/inbox";
import type { InternalConversation } from "@console/api/internalChat";
import type { ActiveContactOpenSuccess } from "@console/contacts/activeContactState";
import { isGroup } from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { IconLock, IconMessage, IconPlus, IconSearch } from "../../../icons";
import {
    conversationPath,
    internalConversationPath,
    internalNewConversationPath,
} from "../../../shell/routes";
import { spacing, useTheme } from "../../../theme";
import {
    AppText,
    Button,
    EmptyState,
    IconButton,
    Screen,
    Skeleton,
    Surface,
    TextField,
    UnderlineTabs,
} from "../../../ui";
import { NewConversationSheet } from "../../activeContact/NewConversationSheet";
import { useActiveContactCapability } from "../../contacts/contactsCapability";
import { ConversationRow } from "../../inbox/ConversationRow";
import {
    useInboxDepartments,
    useInboxWhatsappNumbers,
    useOrgPeople,
    viaNumberFor,
} from "../../inbox/inboxData";
import { useInternalInbox } from "../InternalInboxProvider";
import { usePersonalConversations } from "../personal/usePersonalConversations";
import { InternalConversationRow } from "./InternalConversationRow";
import {
    entryCounts,
    filterEntriesBySearch,
    filterEntriesByTab,
    mergeListEntries,
    personalOwnerName,
    personalRoute,
    type InternalListEntry,
    type InternalTab,
} from "./listEntries";

const INTERNAL_INITIAL_RENDER = 12;

function InternalListSkeleton() {
    const { translate } = useI18n();
    return (
        <View
            testID="internal-list-skeleton"
            accessibilityLabel={translate("internal.loadingLabel")}
            style={{ gap: spacing.md }}
        >
            {[0, 1, 2, 3].map((row) => (
                <Surface key={row} tone="card" rounded="card" padding="lg">
                    <View
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.lg,
                        }}
                    >
                        <Skeleton width={40} height={40} radius="avatar" />
                        <View style={{ flex: 1, gap: spacing.sm }}>
                            <Skeleton width="55%" height={14} />
                            <Skeleton width="82%" height={12} />
                        </View>
                    </View>
                </Surface>
            ))}
        </View>
    );
}

export function InternalListScreen() {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const router = useRouter();
    const inbox = useInternalInbox();
    const personal = usePersonalConversations(inbox.orgId);
    const [search, setSearch] = useState("");
    const [tab, setTab] = useState<InternalTab>("all");
    const [newConversationOpen, setNewConversationOpen] = useState(false);
    const hasPersonal = personal.conversations.length > 0;
    const whatsappNumbers = useInboxWhatsappNumbers(inbox.orgId);
    const departments = useInboxDepartments(inbox.orgId, newConversationOpen);
    const people = useOrgPeople(inbox.orgId, hasPersonal || newConversationOpen);
    const activeContactAvailable = useActiveContactCapability(
        inbox.orgId,
        newConversationOpen,
    );

    const entries = useMemo(
        () => mergeListEntries(inbox.conversations, personal.conversations),
        [inbox.conversations, personal.conversations],
    );

    const titleOf = inbox.conversationTitleOf;
    const base = useMemo(
        () => filterEntriesBySearch(entries, search, titleOf, inbox.names),
        [entries, inbox.names, search, titleOf],
    );
    const visible = useMemo(
        () => filterEntriesByTab(base, tab, inbox.unread),
        [base, inbox.unread, tab],
    );
    const counts = useMemo(
        () => entryCounts(base, inbox.unread),
        [base, inbox.unread],
    );

    const tabs = [
        {
            id: "all",
            label: `${translate("internal.tabAll")} · ${counts.all}`,
        },
        {
            id: "unread",
            label: `${translate("internal.tabUnread")} · ${counts.unread}`,
        },
        {
            id: "direct",
            label: `${translate("internal.tabDirect")} · ${counts.direct}`,
        },
        {
            id: "group",
            label: `${translate("internal.tabGroups")} · ${counts.group}`,
        },
    ];

    const filtered = search.trim() !== "" || tab !== "all";
    const forbidden = inbox.listError instanceof ApiError && inbox.listError.status === 403;
    const noRows = entries.length === 0;
    const loading = noRows && (inbox.listLoading || personal.loading);
    const listFailed = noRows && (inbox.listError !== null || personal.error !== null);
    const now = Date.now();

    const clearFilters = () => {
        setSearch("");
        setTab("all");
    };

    const retry = () => {
        inbox.reloadList();
        personal.reload();
    };

    const openNewConversation = (opened: ActiveContactOpenSuccess) => {
        if (opened.kind === "internal") {
            router.push(internalConversationPath(inbox.orgId, opened.conversationId));
            return;
        }
        router.push(conversationPath(inbox.orgId, opened.conversationId, opened.personal));
    };

    const openNewGroup = () => {
        router.push(internalNewConversationPath(inbox.orgId, "group"));
    };

    const memberLabelOf = (conversation: InboxConversation): string | undefined => {
        const name = personalOwnerName(
            conversation,
            inbox.selfId,
            inbox.selfName,
            inbox.names,
            people,
        );
        return name === "" ? undefined : translate("internal.personalLineMeta", { name });
    };

    const renderItem = ({ item }: { item: InternalListEntry }) => {
        if (item.kind === "internal") {
            const conversation = item.conversation;
            return (
                <InternalConversationRow
                    conversation={conversation}
                    selfId={inbox.selfId}
                    names={inbox.names}
                    preview={inbox.previews[conversation.id] ?? null}
                    pending={inbox.pending[conversation.id] === true}
                    unread={inbox.unread[conversation.id] ?? 0}
                    departmentName={departmentNameOf(conversation, inbox)}
                    now={now}
                    onPress={() => inbox.openConversation(conversation.id)}
                />
            );
        }
        const conversation = item.conversation;
        return (
            <ConversationRow
                orgId={inbox.orgId}
                conversation={conversation}
                actorId={inbox.selfId}
                actorName={inbox.selfName}
                now={now}
                viaNumber={viaNumberFor(conversation, whatsappNumbers)}
                people={people}
                memberLabel={memberLabelOf(conversation)}
                personal
                onPress={() => router.push(personalRoute(inbox.orgId, conversation.id))}
            />
        );
    };

    const header = (
        <View style={{ gap: spacing.md }}>
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                }}
            >
                <AppText
                    testID="internal-list-title"
                    variant="displaySm"
                    tone="primary"
                    accessibilityRole="header"
                    style={{ flex: 1 }}
                    numberOfLines={1}
                >
                    {translate("internal.pageTitle")}
                </AppText>
                {inbox.canWrite ? (
                    <IconButton
                        testID="internal-new-conversation"
                        label={translate("internal.newConversation")}
                        variant="ghost"
                        onPress={() => setNewConversationOpen(true)}
                    >
                        <IconPlus size={18} />
                    </IconButton>
                ) : null}
            </View>
            <TextField
                testID="internal-search"
                hideLabel
                label={translate("internal.searchLabel")}
                value={search}
                onChangeText={setSearch}
                placeholder={translate("internal.searchPlaceholder")}
                leftIcon={<IconSearch size={16} />}
                autoCapitalize="none"
                returnKeyType="search"
            />
        </View>
    );

    const body = loading ? (
        <InternalListSkeleton />
    ) : forbidden ? (
        <EmptyState
            testID="internal-denied-state"
            icon={<IconLock size={22} color={tokens.popTextMuted} />}
            title={translate("inbox.deniedTitle")}
            description={translate("inbox.deniedDescription")}
            action={
                <Button
                    testID="internal-denied-action"
                    variant="secondary"
                    size="sm"
                    onPress={inbox.openInbox}
                >
                    {translate("inbox.deniedAction")}
                </Button>
            }
        />
    ) : listFailed ? (
        <EmptyState
            testID="internal-list-error"
            tone="error"
            title={translate("internal.errorTitle")}
            description={translate("internal.errorDescription")}
            action={
                <Button
                    testID="internal-list-retry"
                    variant="secondary"
                    size="sm"
                    onPress={retry}
                >
                    {translate("internal.retry")}
                </Button>
            }
        />
    ) : visible.length === 0 ? (
        filtered ? (
            <EmptyState
                testID="internal-filtered-empty"
                icon={<IconMessage size={22} color={tokens.popTextMuted} />}
                title={translate("internal.filteredEmptyTitle")}
                description={
                    search.trim() === ""
                        ? translate("internal.filteredEmptyDescription")
                        : translate("internal.filteredEmptySearch", { query: search.trim() })
                }
                action={
                    <Button
                        testID="internal-clear-filters"
                        variant="secondary"
                        size="sm"
                        onPress={clearFilters}
                    >
                        {translate("internal.clearFilters")}
                    </Button>
                }
            />
        ) : (
            <EmptyState
                testID="internal-empty-state"
                icon={<IconMessage size={22} color={tokens.popTextMuted} />}
                title={translate("internal.emptyTitle")}
                description={translate("internal.emptyDescription")}
            />
        )
    ) : (
        <Surface
            testID="internal-list-card"
            tone="card"
            rounded="card"
            padding="none"
            style={{ flex: 1, overflow: "hidden" }}
        >
            <FlatList
                testID="internal-list"
                data={visible}
                keyExtractor={(entry) => entry.key}
                renderItem={renderItem}
                initialNumToRender={INTERNAL_INITIAL_RENDER}
                maxToRenderPerBatch={INTERNAL_INITIAL_RENDER}
                windowSize={7}
                keyboardShouldPersistTaps="handled"
                showsVerticalScrollIndicator={false}
                style={{ flex: 1 }}
            />
        </Surface>
    );

    return (
        <Screen
            testID="internal-list-screen"
            scroll={false}
            header={header}
            tabs={
                <UnderlineTabs
                    testID="internal-list-tabs"
                    label={translate("internal.tabsLabel")}
                    value={tab}
                    onChange={(id) => setTab(id as InternalTab)}
                    tabs={tabs}
                />
            }
        >
            {body}
            <NewConversationSheet
                visible={newConversationOpen}
                orgId={inbox.orgId}
                onClose={() => setNewConversationOpen(false)}
                onOpened={openNewConversation}
                onOpenGroup={openNewGroup}
                people={people}
                departments={departments}
                activeContactAvailable={activeContactAvailable}
            />
        </Screen>
    );
}

function departmentNameOf(
    conversation: InternalConversation,
    inbox: ReturnType<typeof useInternalInbox>,
): string | undefined {
    if (isGroup(conversation)) return undefined;
    const participant = conversation.participants.find(
        (item) => item.actor_id !== inbox.selfId,
    );
    if (participant === undefined) return undefined;
    const departmentId = inbox.memberDepartments[participant.actor_id];
    if (departmentId === undefined) return undefined;
    return inbox.departmentNames[departmentId];
}
