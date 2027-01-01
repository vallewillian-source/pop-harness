import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
    IconRefresh,
    IconUsers,
    SofaBanner,
    SofaButton,
    SofaModal,
    SofaSearchField,
    SofaStatusIndicator,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { requestContactSync, type ContactSource } from "../../api/contacts";
import {
    buildContactIndex,
    type ContactIndexMetrics,
} from "../../contacts/contactIndex";
import { formatContactDateTime } from "../../contacts/contactFormat";
import {
    useContactList,
    type ContactChangeEventLike,
    type ContactListFetcher,
} from "../../contacts/useContactList";
import { useContactSections } from "../../contacts/useContactSections";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useMediaQuery } from "../inbox/responsive";
import { ContactOriginLabel } from "./ContactOriginLabel";
import { ContactDetails } from "./ContactDetails";
import { ContactLetterList, type ContactLetterListHandle } from "./ContactLetterList";
import {
    ContactChannelDisconnected,
    ContactEmptyState,
    ContactErrorState,
    ContactListLoading,
    ContactManyUnnamedState,
    ContactNoResultsState,
    ContactSyncingState,
} from "./ContactStates";
import { LetterIndex } from "./LetterIndex";
import "../../styles/contacts-modal.css";

const MODAL_METRICS: ContactIndexMetrics = { rowHeight: 56, sectionHeight: 28 };
const COMPACT_QUERY = "(max-width: 780px)";

export type ChannelContactsModalProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    orgId: string;
    source: ContactSource;
    canWrite: boolean;
    currentActorId?: string | null;
    canConfigureChannels?: boolean;
    onReconnect?: () => void;
    events?: readonly ContactChangeEventLike[];
    fetcher?: ContactListFetcher;
    debounceMs?: number;
};

function syncTone(state: string | undefined): SofaStatusTone {
    switch (state) {
        case "ok":
            return "success";
        case "syncing":
        case "paused":
            return "attention";
        case "error":
            return "danger";
        default:
            return "muted";
    }
}

export function ChannelContactsModal({
    open,
    onOpenChange,
    orgId,
    source,
    canWrite,
    currentActorId = null,
    canConfigureChannels = false,
    onReconnect,
    events,
    fetcher,
    debounceMs,
}: ChannelContactsModalProps) {
    const { translate: t, locale } = useI18n();
    const compact = useMediaQuery(COMPACT_QUERY);
    const listRef = useRef<ContactLetterListHandle>(null);
    const listPaneRef = useRef<HTMLDivElement>(null);
    const detailsPaneRef = useRef<HTMLDivElement>(null);
    const syncingRef = useRef(false);
    const [search, setSearch] = useState("");
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [currentLetter, setCurrentLetter] = useState("");
    const [syncingRequest, setSyncingRequest] = useState(false);
    const [syncRequestError, setSyncRequestError] = useState(false);

    const live = useOrgEvents(open && events === undefined ? orgId : null, { loadUnread: false });
    const listEvents = events ?? live.events;
    const list = useContactList(orgId, {
        integrationId: source.integration_id,
        query: search,
        enabled: open,
        events: listEvents,
        fetcher,
        debounceMs,
    });
    const reloadList = list.reload;

    useEffect(() => {
        setSearch("");
        setSelectedId(null);
        setSyncRequestError(false);
    }, [source.integration_id]);

    useEffect(() => {
        if (open) return;
        setSearch("");
        setSelectedId(null);
        setSyncRequestError(false);
    }, [open]);

    useEffect(() => {
        if (!open) return;
        const handleTab = (event: KeyboardEvent) => {
            if (event.key !== "Tab") return;
            const root = document.querySelector<HTMLElement>(".poph-contacts-modal");
            if (!root || !(event.target instanceof Node) || !root.contains(event.target)) return;
            const focusables = Array.from(
                root.querySelectorAll<HTMLElement>(
                    'a[href], button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])',
                ),
            ).filter(
                (element) =>
                    element.closest("[aria-hidden='true']") === null &&
                    element.closest("[hidden]") === null,
            );
            if (focusables.length === 0) return;
            event.preventDefault();
            event.stopPropagation();
            const active = document.activeElement;
            const current = active instanceof HTMLElement ? focusables.indexOf(active) : -1;
            if (active === detailsPaneRef.current && !event.shiftKey) {
                const firstAction = focusables.find((element) => detailsPaneRef.current?.contains(element));
                if (firstAction) {
                    firstAction.focus();
                    return;
                }
            }
            const step = event.shiftKey ? -1 : 1;
            const nextIndex =
                current === -1
                    ? event.shiftKey
                        ? focusables.length - 1
                        : 0
                    : (current + step + focusables.length) % focusables.length;
            focusables[nextIndex]?.focus();
        };
        document.addEventListener("keydown", handleTab, true);
        return () => document.removeEventListener("keydown", handleTab, true);
    }, [open]);

    useEffect(() => {
        if (!open || selectedId === null) return;
        const pane = detailsPaneRef.current;
        if (!pane) return;
        pane.scrollTop = 0;
        if (compact) pane.focus();
    }, [compact, open, selectedId]);

    function backToList() {
        setSelectedId(null);
        requestAnimationFrame(() => {
            const pane = listPaneRef.current;
            const target = pane?.querySelector<HTMLElement>('[role="listbox"]') ?? pane?.querySelector("input");
            target?.focus();
        });
    }

    const { letters, items, ensureRange } = useContactSections(list);
    const index = useMemo(() => buildContactIndex(letters, MODAL_METRICS), [letters]);
    const resolvedLetter = index.sections.some((section) => section.letter === currentLetter)
        ? currentLetter
        : (index.sections[0]?.letter ?? "");

    const requestSync = useCallback(async () => {
        if (syncingRef.current) return;
        syncingRef.current = true;
        setSyncingRequest(true);
        setSyncRequestError(false);
        try {
            await requestContactSync(orgId, source.integration_id);
            reloadList();
        } catch {
            setSyncRequestError(true);
        } finally {
            syncingRef.current = false;
            setSyncingRequest(false);
        }
    }, [orgId, source.integration_id, reloadList]);

    const selectContact = useCallback((contact: { id: string }) => {
        setSelectedId(contact.id);
    }, []);

    const clearSearch = useCallback(() => {
        setSearch("");
    }, []);

    const jumpToLetter = useCallback((letter: string) => {
        listRef.current?.jumpToLetter(letter);
    }, []);

    const sync = list.sync;
    const syncState = sync?.state;
    const disconnected = source.connection_state !== "connected";
    const lastUpdated =
        sync?.last_completed_at !== null && sync?.last_completed_at !== undefined
            ? formatContactDateTime(sync.last_completed_at, locale)
            : "—";
    const hasList = list.status === "ready" && index.totalItems > 0;
    const isEmptyChannel =
        list.status === "ready" && index.totalItems === 0 && list.query === "";
    const syncBusy = syncingRequest || syncState === "syncing";
    const canSync = canWrite && !disconnected && !syncRequestError && syncState !== "error";
    const showTopSync =
        canSync &&
        !isEmptyChannel &&
        list.status !== "error" &&
        !(list.status === "loading" && sync === null);
    const syncButton = (
        <SofaButton
            variant={isEmptyChannel ? "primary" : "secondary"}
            size="sm"
            icon={<IconRefresh size={14} aria-hidden="true" />}
            loading={syncBusy}
            disabled={syncBusy || list.status === "loading"}
            onClick={() => void requestSync()}
        >
            {t("contacts.syncNow")}
        </SofaButton>
    );

    function syncLabel(): string {
        if (sync === null && list.status === "error") return t("contacts.loadErrorTitle");
        if (sync === null && list.status === "loading") return t("contacts.loading");
        switch (syncState) {
            case "never":
                return t("contacts.stateNever");
            case "syncing":
                return t("contacts.syncing");
            case "ok":
                return sync?.last_completed_at !== null &&
                    sync?.last_completed_at !== undefined
                    ? `${t("contacts.stateOk")} · ${t("contacts.updatedAt", {
                          date: formatContactDateTime(sync.last_completed_at, locale),
                      })}`
                    : t("contacts.stateOk");
            case "error":
                return t("contacts.stateError");
            case "paused":
                return t("contacts.statePaused");
            default:
                return t("contacts.stateNever");
        }
    }

    let listBody: ReactNode;
    if (list.status === "error") {
        listBody = (
            <div className="poph-contacts-modal__state">
                <ContactErrorState
                    title={t("contacts.loadError")}
                    description={navigator.onLine === false ? t("contacts.offlineHint") : undefined}
                    onRetry={reloadList}
                />
            </div>
        );
    } else if (list.status === "loading") {
        listBody = (
            <div className="poph-contacts-modal__state">
                <ContactListLoading rows={6} />
            </div>
        );
    } else if (list.status === "ready" && index.totalItems === 0) {
        if (list.query !== "") {
            listBody = (
                <div className="poph-contacts-modal__state">
                    <ContactNoResultsState query={list.query} onClear={clearSearch} />
                </div>
            );
        } else if (syncState === "syncing") {
            listBody = (
                <div className="poph-contacts-modal__state">
                    <ContactSyncingState rows={6} />
                </div>
            );
        } else {
            listBody = (
                <div className="poph-contacts-modal__state">
                    <ContactEmptyState
                        icon={<IconUsers size={24} aria-hidden="true" />}
                        title={t("contacts.emptyChannelTitle")}
                        description={disconnected
                            ? t("contacts.disconnectedHint")
                            : sync?.last_completed_at != null
                              ? t("contacts.emptySyncedChannel")
                              : t("contacts.emptyChannel")}
                        action={canSync ? syncButton : undefined}
                    />
                </div>
            );
        }
    } else if (hasList) {
        listBody = (
            <ContactLetterList
                ref={listRef}
                orgId={orgId}
                index={index}
                items={items}
                selectedId={selectedId}
                onSelect={selectContact}
                onCurrentLetterChange={setCurrentLetter}
                ensureRange={ensureRange}
            />
        );
    } else {
        listBody = (
            <div className="poph-contacts-modal__state">
                <ContactListLoading rows={6} />
            </div>
        );
    }

    const showAlerts =
        disconnected ||
        syncState === "error" ||
        syncRequestError ||
        (sync !== null && sync.hidden > 0);
    const reconnectAction = canWrite && onReconnect !== undefined ? onReconnect : undefined;
    const listPane = (
        <div
            ref={listPaneRef}
            className="poph-contacts-modal__list-pane"
            hidden={compact && selectedId !== null}
        >
            <div className="poph-contacts-modal__search">
                <SofaSearchField
                    label={t("contacts.searchLabel")}
                    placeholder={t("contacts.searchPlaceholder")}
                    value={search}
                    onValueChange={setSearch}
                    clearLabel={t("contacts.clearSearchField")}
                    size="md"
                />
            </div>
            {hasList && (
                <div className="poph-contacts-modal__count" role="status">
                    {t(index.totalItems === 1 ? "contacts.totalOne" : "contacts.totalMany", { count: index.totalItems })}
                </div>
            )}
            <div className="poph-contacts-modal__listwrap">
                {listBody}
                {hasList && index.sections.length > 0 && (
                    <LetterIndex
                        sections={index.sections}
                        currentLetter={resolvedLetter}
                        onJump={jumpToLetter}
                    />
                )}
            </div>
        </div>
    );
    const detailsPane = (
        <div
            ref={detailsPaneRef}
            className="poph-contacts-modal__details-pane"
            data-testid="contacts-details-pane"
            tabIndex={-1}
            role="group"
            aria-label={t("contacts.detailsTitle")}
        >
            {selectedId !== null ? (
                <div key={selectedId} className="poph-contacts-modal__details">
                    <ContactDetails
                        orgId={orgId}
                        contactId={selectedId}
                        onBack={compact ? backToList : undefined}
                        canWrite={canWrite}
                        canConfigureChannels={canConfigureChannels}
                        currentActorId={currentActorId}
                        className="poph-contacts-modal__details-body"
                    />
                </div>
            ) : (
                <div className="poph-contacts-modal__invite" data-testid="contacts-invite">
                    <IconUsers size={32} aria-hidden="true" />
                    <strong>{t("contacts.detailsTitle")}</strong>
                    {t("contacts.selectContact")}
                </div>
            )}
        </div>
    );
    const compactClass = compact ? " poph-contacts-modal--compact" : "";

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("contacts.modalTitle", { channel: source.label.trim() || t("contacts.integrationUnknown") })}
            closeLabel={t("contacts.closeDialog")}
            size="xl"
            id="poph-contacts-modal"
            className={`poph-contacts-modal${compactClass}`}
        >
            <div className="poph-contacts-modal__top" hidden={compact && selectedId !== null}>
                <div className="poph-contacts-modal__sync">
                    <div className="poph-contacts-modal__sync-info">
                        <ContactOriginLabel origin={{ kind: source.kind }} />
                        <SofaStatusIndicator tone={syncTone(syncState)}>
                            {syncLabel()}
                        </SofaStatusIndicator>
                    </div>
                    {showTopSync && syncButton}
                </div>
                {showAlerts && (
                    <div className="poph-contacts-modal__alerts">
                        {disconnected && (
                            <ContactChannelDisconnected
                                date={lastUpdated}
                                onReconnect={reconnectAction}
                            />
                        )}
                        {(syncState === "error" || syncRequestError) && (
                            <SofaBanner
                                tone="danger"
                                title={t("contacts.stateError")}
                                action={
                                    canWrite && !disconnected ? (
                                        <SofaButton
                                            variant="subtle"
                                            size="sm"
                                            loading={syncingRequest}
                                            disabled={syncingRequest}
                                            onClick={() => void requestSync()}
                                        >
                                            {t("contacts.retry")}
                                        </SofaButton>
                                    ) : undefined
                                }
                            />
                        )}
                        {sync !== null && sync.hidden > 0 && (
                            <ContactManyUnnamedState
                                hidden={sync.hidden}
                                onReconnect={reconnectAction}
                            />
                        )}
                    </div>
                )}
            </div>
            <div className="poph-contacts-modal__columns">
                {listPane}
                {((!compact && hasList) || selectedId !== null) && detailsPane}
            </div>
        </SofaModal>
    );
}
