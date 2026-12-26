import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
    ActivityIndicator,
    FlatList,
    Pressable,
    RefreshControl,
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
import { formatContactDateTime } from "@console/contacts/contactFormat";
import { useContactList } from "@console/contacts/useContactList";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import {
    IconAddressBook,
    IconAlertTriangle,
    IconChevronDown,
    IconMessage,
    IconRefresh,
    IconSearch,
    IconUser,
} from "../../icons";
import { useSession } from "../../session";
import { useOrgEventsContext } from "../../shell/OrgEventsProvider";
import { contactDetailsPath } from "../../shell/routes";
import { controlBackground, radii, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Button, EmptyState, Skeleton, Surface, TextField } from "../../ui";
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
    originSummary,
    readContactsListSnapshot,
    sourceLabel,
    writeContactsListSnapshot,
    type ContactListLayout,
    type ContactListRow,
} from "./contactListData";
import type { StickyHeader } from "@console/contacts/contactIndex";

export type ContactListScreenProps = {
    orgId: string;
};

const INITIAL_RENDER_ROWS = 24;

function ContactSectionHeader({ letter }: { letter: string }) {
    const { tokens, fontFamilies } = useTheme();
    return (
        <View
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
    subtitle: string;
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
    const name = contact.name.trim() === "" ? "—" : contact.name;
    return (
        <Pressable
            testID={`contact-row-${contact.id}`}
            accessibilityRole="button"
            accessibilityLabel={subtitle === "" ? name : `${name}, ${subtitle}`}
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
                {subtitle === "" ? null : (
                    <AppText
                        testID={`contact-origin-${contact.id}`}
                        variant="bodySm"
                        tone="muted"
                        numberOfLines={1}
                    >
                        {subtitle}
                    </AppText>
                )}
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
    const { tokens, fontFamilies } = useTheme();
    return (
        <View
            testID="contacts-sticky-header"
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
    const [sources, setSources] = useState<ContactSource[]>([]);
    const [sourcesLoaded, setSourcesLoaded] = useState(false);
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

    useEffect(() => {
        if (orgId === "") return;
        let alive = true;
        setSourcesLoaded(false);
        listContactSources(orgId)
            .then((items) => {
                if (!alive) return;
                setSources(items);
                setSourcesLoaded(true);
            })
            .catch(() => {
                if (!alive) return;
                setSources([]);
                setSourcesLoaded(true);
            });
        return () => {
            alive = false;
        };
    }, [orgId]);

    useEffect(() => {
        if (!sourcesLoaded || integrationId === null) return;
        if (!sources.some((source) => source.integration_id === integrationId)) {
            setIntegrationId(null);
        }
    }, [sourcesLoaded, sources, integrationId]);

    const index = useMemo(() => buildContactListIndex(list.letters), [list.letters]);
    const layout = useMemo(() => buildContactListLayout(index, list.items), [index, list.items]);
    const selectedSource =
        integrationId === null
            ? undefined
            : sources.find((source) => source.integration_id === integrationId);
    const personalLabel = t("contacts.personalOption");
    const selectedSourceLabel =
        integrationId === null
            ? t("contacts.orgOption")
            : selectedSource === undefined
              ? t("contacts.orgOption")
              : sourceLabel(selectedSource, personalLabel);
    const channelDisconnected =
        selectedSource !== undefined &&
        (selectedSource.connection_state !== "connected" || selectedSource.status !== "active");
    const sync = list.sync;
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

    const selectSource = useCallback(
        (nextIntegrationId: string | null) => {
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
        [orgId, queryInput],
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
        if (integrationId === null || syncing || !canWrite) return;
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
    }, [integrationId, syncing, canWrite, orgId, reload]);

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
            const subtitle = originSummary(item.contact, {
                personalLabel,
                selectedPersonal: selectedSource?.personal === true,
                sources,
            });
            return (
                <ContactRowItem
                    orgId={orgId}
                    contact={item.contact}
                    subtitle={subtitle}
                    onPress={openContact}
                />
            );
        },
        [orgId, personalLabel, selectedSource?.personal, sources, openContact],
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
                title={offline ? t("contacts.offline") : t("contacts.loadError")}
                description={offline ? t("contacts.loadError") : undefined}
                action={
                    <Button
                        testID="contacts-retry"
                        variant="secondary"
                        size="sm"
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
                    title={t("contacts.noResults", { query: list.query })}
                    action={
                        <Button
                            testID="contacts-clear-search"
                            variant="secondary"
                            size="sm"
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
                    title={t("contacts.emptyOrg")}
                />
            );
        } else if (sync?.state === "syncing" || syncing) {
            body = (
                <EmptyState
                    testID="contacts-syncing"
                    icon={<IconRefresh size={22} />}
                    title={t("contacts.syncing")}
                />
            );
        } else {
            body = (
                <EmptyState
                    testID="contacts-empty-channel"
                    icon={<IconAddressBook size={22} />}
                    title={t("contacts.emptyChannel")}
                    action={
                        canWrite ? (
                            <Button
                                testID="contacts-sync"
                                variant="primary"
                                size="sm"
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
                contentContainerStyle={{ paddingBottom: spacing.xxl }}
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
        integrationId === null ? (
            <IconAddressBook size={16} color={tokens.popTextSecondary} />
        ) : selectedSource?.personal === true ? (
            <IconUser size={16} color={tokens.popTextSecondary} />
        ) : (
            <IconMessage size={16} color={tokens.popTextSecondary} />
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
                    </View>
                    <Pressable
                        testID="contacts-source-button"
                        accessibilityRole="button"
                        accessibilityLabel={`${t("contacts.columnOrigin")}: ${selectedSourceLabel}`}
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
                        label={t("contacts.searchPlaceholder")}
                        placeholder={t("contacts.searchPlaceholder")}
                        value={queryInput}
                        onChangeText={setQueryInput}
                        leftIcon={<IconSearch size={16} />}
                        returnKeyType="search"
                        autoCapitalize="none"
                    />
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
                                    size="sm"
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
                                    size="sm"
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
                <View testID="contacts-body" style={{ flex: 1 }}>
                    {body}
                    {showList && sticky !== null ? <StickyLetter sticky={sticky} /> : null}
                    {showList ? (
                        <LetterIndex
                            letters={list.letters}
                            onSelectLetter={jumpToLetter}
                        />
                    ) : null}
                </View>
                <SourceSheet
                    visible={sheetOpen}
                    onClose={() => setSheetOpen(false)}
                    sources={sources}
                    selected={integrationId}
                    onSelect={selectSource}
                />
            </View>
        </GestureHandlerRootView>
    );
}
