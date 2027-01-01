import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
    ActivityIndicator,
    FlatList,
    Pressable,
    RefreshControl,
    ScrollView,
    View,
    type NativeScrollEvent,
    type NativeSyntheticEvent,
} from "react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { useRouter } from "expo-router";
import { ApiError } from "@console/api/client";
import {
    listContactSources,
    requestContactSync,
    type ContactItem,
    type ContactSource,
} from "@console/api/contacts";
import { summarizeOrigins } from "@console/contacts/contactOrigin";
import type { ActiveContactOpenSuccess } from "@console/contacts/activeContactState";
import { formatContactDateTime, formatContactPhone } from "@console/contacts/contactFormat";
import { useContactList } from "@console/contacts/useContactList";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import {
    IconAddressBook,
    IconAlertTriangle,
    IconChevronDown,
    IconClose,
    IconPlus,
    IconRefresh,
    IconSearch,
} from "../../icons";
import { useSession } from "../../session";
import { useOrgEventsContext } from "../../shell/OrgEventsProvider";
import {
    contactDetailsPath,
    conversationPath,
    internalConversationPath,
} from "../../shell/routes";
import { controlBackground, radii, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Button, EmptyState, IconButton, Skeleton, Surface, TextField } from "../../ui";
import { NewConversationSheet } from "../activeContact/NewConversationSheet";
import { useInboxDepartments, useOrgPeople } from "../inbox/inboxData";
import { useActiveContactCapability } from "./contactsCapability";
import { ListOriginIcon, useOriginColor } from "./ListOriginIcon";
import { LetterIndex } from "./LetterIndex";
import { SourceSheet } from "./SourceSheet";
import {
    CONTACT_ROW_HEIGHT,
    CONTACT_SECTION_HEIGHT,
    buildContactListIndex,
    buildContactListLayout,
    contactFlatIndexAtY,
    contactItemOffsetAtY,
    contactLetterOffset,
    contactRowHeight,
    contactStickyAt,
    visibleOrigins,
    isUnnamed,
    readContactsListSnapshot,
    sourceChannel,
    writeContactsListSnapshot,
    type ContactListRow,
} from "./contactListData";
import type { StickyHeader } from "@console/contacts/contactIndex";

export type ContactListScreenProps = {
    orgId: string;
};

const INITIAL_RENDER_ROWS = 24;

function ContactSectionHeader({ letter }: { letter: string }) {
    const { tokens, fontFamilies } = useTheme();
    const { translate: t } = useI18n();
    return (
        <View
            accessibilityLabel={letter === "#" ? t("contacts.otherCharacters") : letter}
            testID={`contact-section-${letter}`}
            accessibilityRole="header"
            style={{
                height: CONTACT_SECTION_HEIGHT,
                justifyContent: "center",
                paddingHorizontal: spacing.xl,
                backgroundColor: tokens.popBg,
            }}
        >
            <AppText
                variant="labelMd"
                style={{
                    fontSize: 11,
                    lineHeight: 14,
                    fontFamily: fontFamilies.sansBold,
                    color: tokens.popTextMuted,
                }}
            >
                {letter}
            </AppText>
        </View>
    );
}

function ContactPlaceholderRow({ itemOffset }: { itemOffset: number }) {
    return (
        <View
            testID={`contact-placeholder-${itemOffset}`}
            style={{
                height: CONTACT_ROW_HEIGHT,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.lg,
                paddingLeft: spacing.xl,
                paddingRight: 48,
            }}
        >
            <Skeleton width={40} height={40} radius="avatar" />
            <View style={{ flex: 1, gap: spacing.sm }}>
                <Skeleton width={150} height={12} />
                <Skeleton width={90} height={10} />
            </View>
        </View>
    );
}

type ContactRowItemProps = {
    orgId: string;
    contact: ContactItem;
    subtitle: ReturnType<typeof summarizeOrigins>;
    onPress: (contact: ContactItem) => void;
};

function ContactRowItem({ orgId, contact, subtitle, onPress }: ContactRowItemProps) {
    const { tokens, mode } = useTheme();
    const [hovered, setHovered] = useState(false);
    const avatar = useAvatarSource({
        orgId,
        contactId: contact.id,
        version: contact.avatar_version ?? null,
    });
    const { translate: t } = useI18n();
    const color = useOriginColor(subtitle.primary, hovered);
    const textColor = useOriginColor(subtitle.primary, true);
    const name = isUnnamed(contact)
        ? formatContactPhone(contact.name.trim() || contact.phone) || t("contacts.unnamed")
        : contact.name;
    return (
        <Pressable
            testID={`contact-row-${contact.id}`}
            accessibilityRole="button"
            accessibilityLabel={`${name}, ${subtitle.accessibilityLabel}`}
            onPress={() => onPress(contact)}
            onHoverIn={() => setHovered(true)}
            onHoverOut={() => setHovered(false)}
            style={({ pressed }) => ({
                height: CONTACT_ROW_HEIGHT,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.lg,
                paddingLeft: spacing.xl,
                paddingRight: 48,
                backgroundColor:
                    pressed || hovered
                        ? controlBackground("background", mode, "active")
                        : "transparent",
            })}
        >
            <Avatar
                testID={`contact-avatar-${contact.id}`}
                name={name}
                imageSource={avatar === null ? undefined : { uri: avatar }}
                size={40}
            />
            <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                <AppText
                    testID={`contact-name-${contact.id}`}
                    variant="labelMd"
                    tone="primary"
                    numberOfLines={1}
                >
                    {name}
                </AppText>
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.xs }}>
                    {subtitle.primary && <ListOriginIcon origin={subtitle.primary} size={15} color={color} />}
                    <AppText
                        testID={`contact-origin-${contact.id}`}
                        variant="bodySm"
                        style={{ color: textColor, flexShrink: 1 }}
                        numberOfLines={1}
                    >
                        {subtitle.primary?.text ?? t("contacts.noOrigins")}
                    </AppText>
                    {subtitle.more !== "" && <AppText variant="labelMd" tone="secondary">{subtitle.more}</AppText>}
                </View>
            </View>
        </Pressable>
    );
}

function ContactListSkeleton() {
    const { translate: t } = useI18n();
    return (
        <View
            testID="contacts-loading"
            accessibilityState={{ busy: true }}
            accessibilityLabel={t("contacts.loading")}
            style={{ paddingTop: spacing.sm }}
        >
            {[0, 1, 2, 3, 4, 5, 6, 7].map((row) => (
                <View
                    key={row}
                    style={{
                        height: CONTACT_ROW_HEIGHT,
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.lg,
                        paddingLeft: spacing.xl,
                        paddingRight: 48,
                    }}
                >
                    <Skeleton width={40} height={40} radius="avatar" />
                    <View style={{ flex: 1, gap: spacing.sm }}>
                        <Skeleton width={160} height={12} />
                        <Skeleton width={96} height={10} />
                    </View>
                </View>
            ))}
        </View>
    );
}

function StickyLetter({ sticky }: { sticky: StickyHeader }) {
    const { translate: t } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    return (
        <View
            testID="contacts-sticky-header"
            accessibilityRole="header"
            accessibilityLabel={t("contacts.currentLetter", {
                letter: sticky.letter === "#" ? t("contacts.otherCharacters") : sticky.letter,
            })}
            pointerEvents="none"
            style={{
                position: "absolute",
                top: 0,
                left: 0,
                right: 0,
                height: CONTACT_SECTION_HEIGHT,
                justifyContent: "center",
                paddingHorizontal: spacing.xl,
                backgroundColor: tokens.popBg,
                transform: [{ translateY: sticky.pushY }],
                zIndex: 2,
            }}
        >
            <AppText
                testID="contacts-sticky-letter"
                variant="labelMd"
                style={{
                    fontSize: 11,
                    lineHeight: 14,
                    fontFamily: fontFamilies.sansBold,
                    color: tokens.popTextMuted,
                }}
            >
                {sticky.letter}
            </AppText>
        </View>
    );
}

export function ContactListScreen({ orgId }: ContactListScreenProps) {
    const router = useRouter();
    const { translate: t, locale } = useI18n();
    const { tokens } = useTheme();
    const { canWrite } = useSession();
    const orgEvents = useOrgEventsContext();
    const snapshot = useMemo(() => readContactsListSnapshot(orgId), [orgId]);
    const [integrationId, setIntegrationId] = useState<string | null>(
        snapshot?.integrationId ?? null,
    );
    const [queryInput, setQueryInput] = useState(snapshot?.query ?? "");
    const [sheetOpen, setSheetOpen] = useState(false);
    const [newConversationOpen, setNewConversationOpen] = useState(false);
    const [sources, setSources] = useState<ContactSource[]>([]);
    const [sourceStatus, setSourceStatus] = useState<"loading" | "ready" | "error">("loading");
    const [attempt, setAttempt] = useState(0);
    const [height, setHeight] = useState(0);
    const [syncing, setSyncing] = useState(false);
    const [syncError, setSyncError] = useState(false);
    const [refreshing, setRefreshing] = useState(false);
    const [sticky, setSticky] = useState<StickyHeader | null>(null);
    const listRef = useRef<FlatList<ContactListRow>>(null);
    const scrollYRef = useRef(snapshot?.scrollY ?? 0);
    const restoredRef = useRef(false);
    const list = useContactList(orgId, {
        integrationId,
        query: queryInput,
        events: orgEvents.events,
    });
    const people = useOrgPeople(orgId, newConversationOpen);
    const departments = useInboxDepartments(orgId, newConversationOpen);
    const activeContactAvailable = useActiveContactCapability(
        orgId,
        newConversationOpen,
    );

    useEffect(() => {
        if (orgId === "") return;
        let alive = true;
        setSourceStatus("loading");
        listContactSources(orgId)
            .then((items) => {
                if (!alive) return;
                setSources(items);
                setSourceStatus("ready");
            })
            .catch(() => {
                if (!alive) return;
                setSources([]);
                setSourceStatus("error");
            });
        return () => {
            alive = false;
        };
    }, [orgId, attempt]);

    useEffect(() => {
        if (sourceStatus !== "ready" || integrationId === null) return;
        if (!sources.some((source) => source.integration_id === integrationId)) {
            setIntegrationId(null);
        }
    }, [sourceStatus, sources, integrationId]);

    const index = useMemo(() => buildContactListIndex(list.letters), [list.letters]);
    const layout = useMemo(() => buildContactListLayout(index, list.items), [index, list.items]);
    const selectedSource =
        integrationId === null
            ? undefined
            : sources.find((source) => source.integration_id === integrationId);
    const personalLabel = t("contacts.personalOption");
    const origin = selectedSource ? sourceChannel(selectedSource, t) : null;
    const headerColor = useOriginColor(origin, true);
    const selectedSourceLabel = integrationId === null
        ? t("contacts.orgOption")
        : origin?.identifier ?? t("contacts.channelLabel");
    const channelDisconnected =
        selectedSource !== undefined &&
        (selectedSource.connection_state === "disconnected" || selectedSource.status !== "active");
    const sync = list.sync;
    const manyUnnamed = useMemo(() => {
        if (selectedSource?.kind !== "whatsapp") return false;
        let count = 0;
        for (const item of list.items) {
            if (item && isUnnamed(item) && ++count === 3) return true;
        }
        return false;
    }, [list.items, selectedSource]);
    const formatCount = (value: number) => new Intl.NumberFormat(locale).format(value);
    const lastSyncLabel =
        sync?.last_completed_at === null || sync?.last_completed_at === undefined
            ? "—"
            : formatContactDateTime(sync.last_completed_at, locale);
    const loading = list.status === "loading" && list.items.length === 0 && list.error === null;
    const errored = list.status === "error" && list.items.length === 0;
    const isEmpty = list.status === "ready" && list.total === 0;
    const offline = list.error instanceof ApiError && list.error.status === 0;
    const showList = !loading && !errored && !isEmpty && layout.rows.length > 0;

    const viewKey = `${integrationId ?? ""}\u0000${list.query}`;
    const previousViewKey = useRef(viewKey);
    useEffect(() => {
        if (previousViewKey.current === viewKey) return;
        previousViewKey.current = viewKey;
        scrollYRef.current = 0;
        setSticky(null);
        writeContactsListSnapshot(orgId, { integrationId, query: queryInput, scrollY: 0 });
        listRef.current?.scrollToOffset({ offset: 0, animated: false });
    }, [viewKey, integrationId, queryInput, orgId]);

    const restoreIndex = showList ? contactFlatIndexAtY(layout, scrollYRef.current) : 0;

    const ensureRange = list.ensureRange;
    useEffect(() => {
        if (restoredRef.current) return;
        if (list.status !== "ready" || layout.rows.length === 0) return;
        restoredRef.current = true;
        const saved = scrollYRef.current;
        if (saved <= 0) return;
        const offset = contactItemOffsetAtY(index, saved);
        ensureRange(Math.max(0, offset - 20), offset + 21);
        setSticky(contactStickyAt(index, saved));
    }, [list.status, layout.rows.length, index, ensureRange]);

    const openContact = useCallback(
        (contact: ContactItem) => {
            writeContactsListSnapshot(orgId, {
                integrationId,
                query: queryInput,
                scrollY: scrollYRef.current,
            });
            router.push(contactDetailsPath(orgId, contact.id));
        },
        [orgId, integrationId, queryInput, router],
    );

    const openNewConversation = useCallback(
        (opened: ActiveContactOpenSuccess) => {
            if (opened.kind === "internal") {
                router.push(internalConversationPath(orgId, opened.conversationId));
                return;
            }
            router.push(conversationPath(orgId, opened.conversationId, opened.personal));
        },
        [orgId, router],
    );

    const selectSource = useCallback(
        (nextIntegrationId: string | null) => {
            if (nextIntegrationId === integrationId) return;
            setSyncError(false);
            scrollYRef.current = 0;
            setSticky(null);
            setIntegrationId(nextIntegrationId);
            writeContactsListSnapshot(orgId, {
                integrationId: nextIntegrationId,
                query: queryInput,
                scrollY: 0,
            });
        },
        [orgId, queryInput, integrationId],
    );

    const handleScroll = useCallback(
        (event: NativeSyntheticEvent<NativeScrollEvent>) => {
            if (layout.rows.length === 0) return;
            const y = Math.max(0, event.nativeEvent.contentOffset?.y ?? 0);
            scrollYRef.current = y;
            const nextSticky = contactStickyAt(index, y);
            setSticky((previous) => {
                if (previous === null && nextSticky === null) return previous;
                if (
                    previous !== null &&
                    nextSticky !== null &&
                    previous.letter === nextSticky.letter &&
                    previous.pushY === nextSticky.pushY
                ) {
                    return previous;
                }
                return nextSticky;
            });
            const topOffset = contactItemOffsetAtY(index, y);
            const viewport = event.nativeEvent.layoutMeasurement?.height ?? 0;
            const bottomOffset =
                viewport > 0 ? contactItemOffsetAtY(index, y + viewport) : topOffset + 20;
            ensureRange(Math.max(0, topOffset), Math.max(topOffset + 1, bottomOffset + 1));
            writeContactsListSnapshot(orgId, { integrationId, query: queryInput, scrollY: y });
        },
        [layout.rows.length, index, ensureRange, orgId, integrationId, queryInput],
    );

    const jumpToLetter = useCallback(
        (letter: string) => {
            const y = contactLetterOffset(index, letter);
            if (y === null) return;
            const offset = contactItemOffsetAtY(index, y);
            ensureRange(Math.max(0, offset - 20), offset + 21);
            scrollYRef.current = y;
            setSticky(contactStickyAt(index, y));
            listRef.current?.scrollToOffset({ offset: y, animated: false });
        },
        [index, ensureRange],
    );

    const reload = list.reload;
    const requestSync = useCallback(async () => {
        if (integrationId === null || syncing || !canWrite || !selectedSource) return;
        setSyncing(true);
        setSyncError(false);
        try {
            await requestContactSync(orgId, integrationId);
            reload();
        } catch {
            setSyncError(true);
        } finally {
            setSyncing(false);
        }
    }, [integrationId, syncing, canWrite, orgId, reload, selectedSource]);

    const handleRefresh = useCallback(() => {
        setRefreshing(true);
        reload();
        setRefreshing(false);
    }, [reload]);

    const renderItem = useCallback(
        ({ item }: { item: ContactListRow }) => {
            if (item.kind === "header") {
                return <ContactSectionHeader letter={item.letter} />;
            }
            if (item.contact === null) {
                return <ContactPlaceholderRow itemOffset={item.itemOffset} />;
            }
            const subtitle = summarizeOrigins(visibleOrigins(item.contact, {
                personalLabel,
                selectedPersonal: selectedSource?.personal === true,
                sources: sourceStatus === "ready" ? sources : undefined,
            }), t);
            return (
                <ContactRowItem
                    orgId={orgId}
                    contact={item.contact}
                    subtitle={subtitle}
                    onPress={openContact}
                />
            );
        },
        [t, orgId, personalLabel, selectedSource?.personal, sourceStatus, sources, openContact],
    );

    const getItemLayout = useCallback(
        (_data: ArrayLike<ContactListRow> | null | undefined, rowIndex: number) => ({
            length: contactRowHeight(layout.rows[rowIndex]),
            offset: layout.offsets[rowIndex] ?? 0,
            index: rowIndex,
        }),
        [layout.rows, layout.offsets],
    );

    let body: ReactNode;
    if (loading) {
        body = <ContactListSkeleton />;
    } else if (errored) {
        body = (
            <EmptyState
                testID="contacts-error"
                tone="error"
                icon={<IconAlertTriangle size={22} />}
                title={offline ? t("contacts.offline") : t("contacts.loadErrorTitle")}
                description={offline ? t("contacts.offlineHint") : t("contacts.loadError")}
                action={
                    <Button
                        testID="contacts-retry"
                        variant="secondary"
                        size="md"
                        onPress={reload}
                    >
                        {t("contacts.retry")}
                    </Button>
                }
            />
        );
    } else if (isEmpty) {
        if (list.query !== "") {
            body = (
                <EmptyState
                    testID="contacts-no-results"
                    icon={<IconSearch size={22} />}
                    title={t("contacts.noResultsTitle")}
                    description={t("contacts.searchHint")}
                    action={
                        <Button
                            testID="contacts-clear-search"
                            variant="secondary"
                            size="md"
                            onPress={() => setQueryInput("")}
                        >
                            {t("contacts.clearSearch")}
                        </Button>
                    }
                />
            );
        } else if (integrationId === null) {
            body = (
                <EmptyState
                    testID="contacts-empty-org"
                    icon={<IconAddressBook size={22} />}
                    title={t("contacts.emptyOrgTitle")}
                    description={t("contacts.emptyOrg")}
                />
            );
        } else if (sync?.state === "syncing" || syncing) {
            body = (
                <EmptyState
                    testID="contacts-syncing"
                    icon={<IconRefresh size={22} />}
                    title={t("contacts.syncingTitle")}
                    description={t("contacts.syncingHint")}
                />
            );
        } else {
            body = (
                <EmptyState
                    testID="contacts-empty-channel"
                    icon={<IconAddressBook size={22} />}
                    title={channelDisconnected ? t("contacts.disconnectedTitle") : t("contacts.emptyChannelTitle")}
                    description={channelDisconnected ? t("contacts.disconnectedHint") :
                        sync?.last_completed_at != null ? t("contacts.emptySyncedChannel") : t("contacts.emptyChannel")}
                    action={
                        canWrite && selectedSource && !channelDisconnected && !syncError && sync?.state !== "error" ? (
                            <Button
                                testID="contacts-sync"
                                variant="primary"
                                size="md"
                                icon={<IconRefresh size={16} />}
                                loading={syncing}
                                onPress={() => {
                                    void requestSync();
                                }}
                            >
                                {t("contacts.syncNow")}
                            </Button>
                        ) : undefined
                    }
                />
            );
        }
    } else {
        body = (
            <FlatList
                ref={listRef}
                testID="contacts-list"
                accessibilityLabel={t("contacts.listLabel")}
                data={layout.rows}
                keyExtractor={(row) => row.key}
                renderItem={renderItem}
                getItemLayout={getItemLayout}
                initialScrollIndex={restoreIndex}
                initialNumToRender={INITIAL_RENDER_ROWS}
                maxToRenderPerBatch={INITIAL_RENDER_ROWS}
                windowSize={7}
                onScroll={handleScroll}
                scrollEventThrottle={16}
                showsVerticalScrollIndicator={false}
                keyboardShouldPersistTaps="handled"
                contentContainerStyle={{ paddingBottom: Math.max(spacing.xxl, height - (index.sections.at(-1)?.height ?? 0)) }}
                refreshControl={
                    <RefreshControl
                        refreshing={refreshing}
                        onRefresh={handleRefresh}
                        tintColor={tokens.popTextSecondary}
                        colors={[tokens.pophAccentInk]}
                        progressBackgroundColor={tokens.popSurfaceRaised}
                    />
                }
            />
        );
    }

    const headerIcon =
        origin === null ? (
            <IconAddressBook size={16} color={tokens.popTextSecondary} />
        ) : (
            <ListOriginIcon origin={origin} size={18} color={headerColor} />
        );

    return (
        <GestureHandlerRootView style={{ flex: 1 }}>
            <View
                testID="contacts-screen"
                style={{ flex: 1, backgroundColor: tokens.popBg }}
            >
                <View
                    testID="contacts-header"
                    style={{
                        gap: spacing.md,
                        paddingTop: spacing.md,
                        paddingBottom: spacing.sm,
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    <View
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.md,
                        }}
                    >
                        <AppText
                            testID="contacts-title"
                            variant="displaySm"
                            tone="primary"
                            accessibilityRole="header"
                            numberOfLines={1}
                            style={{ flex: 1 }}
                        >
                            {t("contacts.title")}
                        </AppText>
                        {list.status === "ready" && list.total > 0 ? (
                            <AppText testID="contacts-total" variant="bodySm" tone="muted">
                                {t(
                                    list.total === 1
                                        ? "contacts.totalOne"
                                        : "contacts.totalMany",
                                    { count: formatCount(list.total) },
                                )}
                            </AppText>
                        ) : null}
                        {canWrite ? (
                            <IconButton
                                testID="contacts-new-conversation"
                                label={t("contacts.newConversation")}
                                variant="ghost"
                                onPress={() => setNewConversationOpen(true)}
                            >
                                <IconPlus size={18} />
                            </IconButton>
                        ) : null}
                    </View>
                    <Pressable
                        testID="contacts-source-button"
                        accessibilityRole="button"
                        accessibilityLabel={`${t("contacts.sourceLabel")}: ${selectedSourceLabel}`}
                        onPress={() => setSheetOpen(true)}
                        style={({ pressed }) => ({
                            minHeight: 44,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.sm,
                            paddingHorizontal: spacing.lg,
                            borderRadius: radii.button,
                            backgroundColor: pressed
                                ? tokens.popSurfaceHover
                                : tokens.popSurfaceCard,
                        })}
                    >
                        {headerIcon}
                        <AppText
                            testID="contacts-source-label"
                            variant="labelMd"
                            tone="primary"
                            numberOfLines={1}
                            style={{ flex: 1 }}
                        >
                            {selectedSourceLabel}
                        </AppText>
                        <IconChevronDown size={14} color={tokens.popTextMuted} />
                    </Pressable>
                    <TextField
                        testID="contacts-search"
                        inputTestID="contacts-search-input"
                        hideLabel
                        label={t("contacts.searchLabel")}
                        rightSlot={queryInput ? (
                            <IconButton
                                label={t("contacts.clearSearchField")}
                                icon={<IconClose />}
                                size={44}
                                onPress={() => setQueryInput("")}
                            />
                        ) : undefined}
                        placeholder={t("contacts.searchPlaceholder")}
                        value={queryInput}
                        onChangeText={setQueryInput}
                        leftIcon={<IconSearch size={16} />}
                        returnKeyType="search"
                        autoCapitalize="none"
                    />
                    {showList && list.error != null && (
                        <View style={{ gap: spacing.sm }}>
                            <AppText tone="danger">{offline ? t("contacts.offline") : t("contacts.loadError")}</AppText>
                            <Button variant="secondary" onPress={reload}>{t("contacts.retry")}</Button>
                        </View>
                    )}
                    {sync?.state === "paused" && !channelDisconnected && (
                        <AppText variant="bodySm" tone="warning">{t("contacts.statePaused")}</AppText>
                    )}
                    {channelDisconnected ? (
                        <Surface
                            testID="contacts-disconnected"
                            tone="warn"
                            rounded="card"
                            padding="lg"
                            style={{ gap: spacing.md }}
                        >
                            <AppText variant="bodySm" tone="warning">
                                {t("contacts.disconnected", { date: lastSyncLabel })}
                            </AppText>
                            {canWrite ? (
                                <Button
                                    testID="contacts-reconnect"
                                    variant="secondary"
                                    size="md"
                                    loading={syncing}
                                    onPress={() => {
                                        void requestSync();
                                    }}
                                >
                                    {t("contacts.reconnect")}
                                </Button>
                            ) : null}
                        </Surface>
                    ) : null}
                    {!channelDisconnected && integrationId !== null && (syncError || sync?.state === "error") ? (
                        <Surface
                            testID="contacts-sync-error"
                            tone="danger"
                            rounded="card"
                            padding="lg"
                            style={{ gap: spacing.md }}
                        >
                            <AppText variant="bodySm" tone="danger">
                                {t("contacts.stateError")}
                            </AppText>
                            {canWrite ? (
                                <Button
                                    testID="contacts-sync-retry"
                                    variant="secondary"
                                    size="md"
                                    loading={syncing}
                                    onPress={() => {
                                        void requestSync();
                                    }}
                                >
                                    {t("contacts.retry")}
                                </Button>
                            ) : null}
                        </Surface>
                    ) : null}
                    {manyUnnamed && !channelDisconnected && (
                        <View testID="contacts-unnamed" style={{ gap: spacing.xs }}>
                            <AppText variant="labelMd">{t("contacts.manyUnnamedTitle")}</AppText>
                            <AppText variant="bodySm" tone="secondary">{t("contacts.manyUnnamed")}</AppText>
                        </View>
                    )}
                    {sync !== null && sync.hidden > 0 ? (
                        <AppText testID="contacts-hidden" variant="bodySm" tone="muted">
                            {t(sync.hidden === 1 ? "contacts.hiddenOne" : "contacts.hiddenMany", {
                                count: formatCount(sync.hidden),
                            })}
                        </AppText>
                    ) : null}
                    {sync?.state === "syncing" && !isEmpty ? (
                        <View
                            testID="contacts-syncing-banner"
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.sm,
                            }}
                        >
                            <ActivityIndicator size="small" color={tokens.popTextMuted} />
                            <AppText variant="bodySm" tone="muted">
                                {t("contacts.syncing")}
                            </AppText>
                        </View>
                    ) : null}
                </View>
                <View testID="contacts-body" style={{ flex: 1, overflow: "hidden" }}
                    onLayout={event => setHeight(event.nativeEvent.layout.height)}>
                    {isEmpty || errored ? (
                        <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={{ flexGrow: 1, justifyContent: "center" }}>
                            {body}
                        </ScrollView>
                    ) : body}
                    {showList && sticky !== null ? <StickyLetter sticky={sticky} /> : null}
                    {showList ? (
                        <LetterIndex
                            letters={list.letters}
                            currentLetter={sticky?.letter ?? index.sections[0]?.letter}
                            onSelectLetter={jumpToLetter}
                        />
                    ) : null}
                </View>
                <SourceSheet
                    visible={sheetOpen}
                    onClose={() => setSheetOpen(false)}
                    loading={sourceStatus === "loading"}
                    failed={sourceStatus === "error"}
                    onRetry={() => setAttempt(value => value + 1)}
                    sources={sources}
                    selected={integrationId}
                    onSelect={selectSource}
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
        </GestureHandlerRootView>
    );
}
