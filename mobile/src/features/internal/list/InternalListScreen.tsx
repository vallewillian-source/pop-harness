import { useMemo, useState } from "react";
import { View } from "react-native";
import { ApiError } from "@console/api/client";
import type { InternalConversation } from "@console/api/internalChat";
import { actorLabel, isGroup } from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { IconLock, IconMessage, IconSearch } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import {
    AppText,
    Button,
    EmptyState,
    Screen,
    Skeleton,
    Surface,
    TextField,
    UnderlineTabs,
} from "../../../ui";
import { useInternalInbox } from "../InternalInboxProvider";
import { InternalConversationRow } from "./InternalConversationRow";

type InternalTab = "all" | "unread" | "direct" | "group";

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
    const inbox = useInternalInbox();
    const [search, setSearch] = useState("");
    const [tab, setTab] = useState<InternalTab>("all");

    const matches = useMemo(() => {
        const query = search.trim().toLowerCase();
        return (conversation: InternalConversation) => {
            if (query === "") return true;
            if (inbox.conversationTitleOf(conversation).toLowerCase().includes(query)) {
                return true;
            }
            return conversation.participants.some((participant) =>
                actorLabel(participant.actor_id, inbox.names).toLowerCase().includes(query),
            );
        };
    }, [inbox, search]);

    const base = useMemo(
        () => inbox.conversations.filter(matches),
        [inbox.conversations, matches],
    );

    const inTab = (conversation: InternalConversation, id: InternalTab): boolean => {
        switch (id) {
            case "all":
                return true;
            case "unread":
                return (inbox.unread[conversation.id] ?? 0) > 0;
            case "direct":
                return !isGroup(conversation);
            case "group":
                return isGroup(conversation);
        }
    };

    const visible = base.filter((conversation) => inTab(conversation, tab));
    const countOf = (id: InternalTab) =>
        base.filter((conversation) => inTab(conversation, id)).length;

    const tabs = [
        {
            id: "all",
            label: `${translate("internal.tabAll")} · ${countOf("all")}`,
        },
        {
            id: "unread",
            label: `${translate("internal.tabUnread")} · ${countOf("unread")}`,
        },
        {
            id: "direct",
            label: `${translate("internal.tabDirect")} · ${countOf("direct")}`,
        },
        {
            id: "group",
            label: `${translate("internal.tabGroups")} · ${countOf("group")}`,
        },
    ];

    const filtered = search.trim() !== "" || tab !== "all";
    const forbidden = inbox.listError instanceof ApiError && inbox.listError.status === 403;
    const now = Date.now();

    const clearFilters = () => {
        setSearch("");
        setTab("all");
    };

    const header = (
        <View style={{ gap: spacing.md }}>
            <AppText
                testID="internal-list-title"
                variant="displaySm"
                tone="primary"
                accessibilityRole="header"
            >
                {translate("internal.pageTitle")}
            </AppText>
            <TextField
                testID="internal-search"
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

    const feedDown = inbox.feedStatus === "retrying" || inbox.feedStatus === "failed";

    const body =
        inbox.listLoading && inbox.conversations.length === 0 ? (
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
        ) : inbox.listError !== null && inbox.conversations.length === 0 ? (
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
                        onPress={inbox.reloadList}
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
                testID="internal-list"
                tone="card"
                rounded="card"
                padding="none"
                style={{ overflow: "hidden" }}
            >
                {visible.map((conversation, index) => (
                    <InternalConversationRow
                        key={conversation.id}
                        conversation={conversation}
                        selfId={inbox.selfId}
                        names={inbox.names}
                        preview={inbox.previews[conversation.id] ?? null}
                        pending={inbox.pending[conversation.id] === true}
                        unread={inbox.unread[conversation.id] ?? 0}
                        departmentName={departmentNameOf(conversation, inbox)}
                        showDivider={index < visible.length - 1}
                        now={now}
                        onPress={() => inbox.openConversation(conversation.id)}
                    />
                ))}
            </Surface>
        );

    return (
        <Screen
            testID="internal-list-screen"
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
            {feedDown ? (
                <Surface
                    testID="internal-feed-banner"
                    tone="warn"
                    rounded="control"
                    padding="lg"
                    bordered
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                    }}
                >
                    <AppText variant="bodySm" tone="warning" style={{ flex: 1 }}>
                        {translate("inbox.feedReconnecting")}
                    </AppText>
                    <Button
                        testID="internal-feed-reconnect"
                        variant="subtle"
                        size="sm"
                        onPress={inbox.reconnectFeed}
                    >
                        {translate("inbox.feedReconnectNow")}
                    </Button>
                </Surface>
            ) : null}
            {body}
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
