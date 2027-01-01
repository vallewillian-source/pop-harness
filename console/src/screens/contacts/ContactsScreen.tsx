import {
    useCallback,
    useEffect,
    useMemo,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
    type ReactNode,
} from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
    SofaBanner,
    SofaButton,
    IconAlertCircle,
    IconPlus,
    SofaModal,
    SofaPagination,
    SofaSearchField,

} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    listContactSources,
    requestContactSync,
    type ContactItem,
    type ContactSource,
} from "../../api/contacts";
import { ContactSourcePicker } from "../../components/contacts/ContactSourcePicker";
import { ContactTable } from "../../components/contacts/ContactTable";
import { ContactLetterList, type ContactLetterListHandle } from "../../components/contacts/ContactLetterList";
import { LetterIndex } from "../../components/contacts/LetterIndex";
import { buildContactIndex } from "../../contacts/contactIndex";
import { useContactSections } from "../../contacts/useContactSections";
import { ContactDetails } from "../../components/contacts/ContactDetails";
import { ActiveContactModal } from "../../components/contacts/activeContact";
import { actorIdForUserId } from "../../components/internal/internalData";
import {
    ContactChannelDisconnected,
    ContactEmptyChannelState,
    ContactEmptyState,
    ContactEmptyOrgState,
    ContactErrorState,
    ContactListLoading,
    ContactManyUnnamedState,
    ContactNoResultsState,
    ContactOfflineState,
    ContactSyncingState,
} from "../../components/contacts/ContactStates";
import { formatContactDateTime } from "../../contacts/contactFormat";
import { useContactList } from "../../contacts/useContactList";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { PageHeader } from "../../ui/PageHeader";
import "../../styles/contacts-screen.css";

export const CONTACTS_PAGE_SIZE = 50;
export const CONTACTS_PARAM_INTEGRATION = "integration_id";
export const CONTACTS_PARAM_PAGE = "page";
export const CONTACTS_PARAM_CONTACT = "contact_id";
export const CONTACTS_UNNAMED_HINT_MIN = 3;

const metrics = { rowHeight: 64, sectionHeight: 28 };

function readTextParam(params: URLSearchParams, name: string): string | null {
    const raw = params.get(name)?.trim() ?? "";
    return raw === "" ? null : raw;
}

export function parseContactsPage(raw: string | null): number {
    const clean = raw?.trim() ?? "";
    if (!/^\d+$/.test(clean)) return 1;
    const value = Number(clean);
    return Number.isSafeInteger(value) && value >= 1 ? value : 1;
}

export function contactIsUnnamed(item: Pick<ContactItem, "name" | "phone">): boolean {
    const name = item.name.trim();
    if (name === "") return true;
    const phone = item.phone?.trim() ?? "";
    const digits = (value: string) => value.replace(/\D/g, "");
    const nameDigits = digits(name);
    if (phone !== "" && (name === phone || (nameDigits !== "" && nameDigits === digits(phone)))) {
        return true;
    }
    if (!/^[0-9 +().-]+$/.test(name)) return false;
    return nameDigits !== "";
}

function failureMessage(failure: unknown): string | undefined {
    if (failure instanceof ApiError) {
        const message = failure.message.trim();
        return message === "" ? undefined : message;
    }
    if (failure instanceof Error) {
        const message = failure.message.trim();
        return message === "" ? undefined : message;
    }
    return undefined;
}

function isOfflineFailure(failure: unknown): boolean {
    return failure instanceof ApiError && failure.status === 0;
}

type ContactsScreenContentProps = {
    orgId: string;
};

function ContactsScreenContent({ orgId }: ContactsScreenContentProps) {
    const navigate = useNavigate();
    const { translate: t, locale } = useI18n();
    const { session, canWrite, canAdmin } = useSession();
    const [startOpen, setStartOpen] = useState(false);
    const currentActorId =
        session?.user?.id === undefined || session.user.id === null
            ? null
            : actorIdForUserId(session.user.id);
    const [searchParams, setSearchParams] = useSearchParams();
    const integrationId = readTextParam(searchParams, CONTACTS_PARAM_INTEGRATION);
    const page = parseContactsPage(searchParams.get(CONTACTS_PARAM_PAGE));
    const contactId = readTextParam(searchParams, CONTACTS_PARAM_CONTACT);

    const [queryInput, setQueryInput] = useState("");
    const [sourceRetry, setSourceRetry] = useState(0);
    const [sources, setSources] = useState<ContactSource[]>([]);
    const [sourcesStatus, setSourcesStatus] = useState<"loading" | "ready" | "error">("loading");
    const [retryToken, setRetryToken] = useState(0);
    const [retrying, setRetrying] = useState(false);
    const [syncingRequest, setSyncingRequest] = useState(false);
    const [syncError, setSyncError] = useState<string | null>(null);
    const tableRef = useRef<HTMLDivElement>(null);
    const triggerRef = useRef<HTMLElement | null>(null);
    const previousContactRef = useRef<string | null>(contactId);
    const syncLock = useRef(false);
    const feed = useOrgEvents(orgId, { loadUnread: false });

    const updateParams = useCallback(
        (changes: Record<string, string | null>, options: { replace?: boolean } = {}) => {
            setSearchParams(
                (current) => {
                    const next = new URLSearchParams(current);
                    for (const [name, value] of Object.entries(changes)) {
                        if (value === null || value === "") next.delete(name);
                        else next.set(name, value);
                    }
                    return next;
                },
                { replace: options.replace === true },
            );
        },
        [setSearchParams],
    );

    useEffect(() => {
        let active = true;
        const controller = new AbortController();
        setSources([]);
        setSourcesStatus("loading");
        listContactSources(orgId, { signal: controller.signal })
            .then((items) => {
                if (!active) return;
                setSources(items);
                setSourcesStatus("ready");
            })
            .catch(() => {
                if (!active || controller.signal.aborted) return;
                setSources([]);
                setSourcesStatus("error");
            });
        return () => {
            active = false;
            controller.abort();
        };
    }, [orgId, sourceRetry]);

    useEffect(() => {
        if (sourcesStatus !== "ready") return;
        if (integrationId === null) return;
        if (sources.some((source) => source.integration_id === integrationId)) return;
        updateParams(
            { [CONTACTS_PARAM_INTEGRATION]: null, [CONTACTS_PARAM_PAGE]: null },
            { replace: true },
        );
    }, [sourcesStatus, sources, integrationId, updateParams]);

    useEffect(() => {
        setSyncError(null);
    }, [integrationId]);

    const list = useContactList(orgId, {
        integrationId,
        query: queryInput,
        pageSize: CONTACTS_PAGE_SIZE,
        events: feed.events,
    });

    const channelNotFound =
        integrationId !== null && list.error instanceof ApiError && list.error.status === 404;

    useEffect(() => {
        if (!channelNotFound) return;
        updateParams(
            { [CONTACTS_PARAM_INTEGRATION]: null, [CONTACTS_PARAM_PAGE]: null },
            { replace: true },
        );
    }, [channelNotFound, updateParams]);

    const total = list.status === "ready" ? list.total : null;
    const pageCount =
        total === null ? Math.max(1, page) : Math.max(1, Math.ceil(total / CONTACTS_PAGE_SIZE));
    const currentPage = total === null ? page : Math.min(page, pageCount);
    const pageOffset = (currentPage - 1) * CONTACTS_PAGE_SIZE;
    const { items, letters, ensureRange } = useContactSections(list);
    const pageEnd = Math.min(pageOffset + CONTACTS_PAGE_SIZE, list.total);
    const pageItems = useMemo(() => items.slice(pageOffset, pageEnd)
        .filter((item): item is ContactItem => item !== null), [items, pageOffset, pageEnd]);
    const pageLoaded = list.status === "ready" && pageItems.length === pageEnd - pageOffset;
    const index = useMemo(() => buildContactIndex(letters, metrics), [letters]);
    const pageIndex = useMemo(() => buildContactIndex(letters.map(({ letter, offset, count }) => ({
        letter,
        offset: Math.max(0, offset - pageOffset),
        count: Math.min(offset + count, pageEnd) - Math.max(offset, pageOffset),
    })), metrics), [letters, pageEnd, pageOffset]);
    const [currentLetter, setCurrentLetter] = useState("");
    const letterList = useRef<ContactLetterListHandle>(null);
    const pendingJump = useRef<string | null>(null);
    const ensurePageRange = useCallback((start: number, end: number) => {
        ensureRange(pageOffset + start, pageOffset + end);
    }, [ensureRange, pageOffset]);

    useEffect(() => {
        if (!pageLoaded || !pendingJump.current) return;
        letterList.current?.jumpToLetter(pendingJump.current);
        pendingJump.current = null;
    }, [pageLoaded, pageOffset]);

    useEffect(() => {
        if (list.status !== "ready" || total === null) return;
        const maxPage = Math.max(1, Math.ceil(total / CONTACTS_PAGE_SIZE));
        if (page <= maxPage) return;
        updateParams(
            { [CONTACTS_PARAM_PAGE]: maxPage <= 1 ? null : String(maxPage) },
            { replace: true },
        );
    }, [list.status, total, page, updateParams]);

    useEffect(() => {
        if (list.status === "ready" && !pageLoaded) ensureRange(pageOffset, pageEnd);
    }, [pageOffset, pageEnd, retryToken, pageLoaded, list.status, ensureRange]);

    useEffect(() => {
        setRetrying(false);
    }, [list.error, list.status, pageLoaded]);

    const retryList = useCallback(() => {
        setRetrying(true);
        setRetryToken((value) => value + 1);
        if (list.status === "error") list.reload();
    }, [list.status, list.reload]);

    const openContact = useCallback(
        (id: string, trigger?: HTMLElement | null) => {
            triggerRef.current =
                trigger ??
                (document.activeElement instanceof HTMLElement ? document.activeElement : null);
            setSearchParams((current) => {
                const next = new URLSearchParams(current);
                next.set(CONTACTS_PARAM_CONTACT, id);
                return next;
            });
        },
        [setSearchParams],
    );

    useEffect(() => {
        const previous = previousContactRef.current;
        previousContactRef.current = contactId;
        if (previous === null || contactId !== null) return;
        const stored = triggerRef.current;
        triggerRef.current = null;
        if (stored !== null && document.contains(stored)) {
            stored.focus();
            return;
        }
        const buttons = Array.from(
            tableRef.current?.querySelectorAll<HTMLButtonElement>(".poph-contacts__row-button") ??
                [],
        );
        buttons.find((button) => button.dataset.contactId === previous)?.focus();
    }, [contactId]);

    const closeContact = useCallback(() => {
        updateParams({ [CONTACTS_PARAM_CONTACT]: null }, { replace: true });
    }, [updateParams]);

    const changeSource = useCallback(
        (value: string) => {
            const next = value === "" ? null : value;
            setSyncError(null);
            updateParams({
                [CONTACTS_PARAM_INTEGRATION]: next,
                [CONTACTS_PARAM_PAGE]: null,
            });
        },
        [updateParams],
    );

    const updateQuery = useCallback(
        (value: string) => {
            setQueryInput(value);
            if (page > 1 && value.trim() !== queryInput.trim()) {
                updateParams({ [CONTACTS_PARAM_PAGE]: null }, { replace: true });
            }
        },
        [page, queryInput, updateParams],
    );

    const clearSearch = useCallback(() => {
        setQueryInput("");
        if (page > 1) updateParams({ [CONTACTS_PARAM_PAGE]: null }, { replace: true });
    }, [page, updateParams]);

    const goToPage = useCallback(
        (next: number) => {
            const clamped = Math.max(1, Math.min(pageCount, next));
            updateParams({ [CONTACTS_PARAM_PAGE]: clamped <= 1 ? null : String(clamped) });
        },
        [pageCount, updateParams],
    );

    const openChannels = useCallback(() => {
        navigate(`/orgs/${encodeURIComponent(orgId)}/channels`);
    }, [navigate, orgId]);

    const syncChannel = useCallback(async () => {
        if (integrationId === null || syncLock.current) return;
        syncLock.current = true;
        setSyncingRequest(true);
        setSyncError(null);
        try {
            await requestContactSync(orgId, integrationId);
            list.reload();
        } catch (failure) {
            setSyncError(failureMessage(failure) ?? t("contacts.stateError"));
        } finally {
            syncLock.current = false;
            setSyncingRequest(false);
        }
    }, [integrationId, list.reload, orgId, t]);

    const handleTableKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
        const buttons = Array.from(
            tableRef.current?.querySelectorAll<HTMLButtonElement>(".poph-contacts__row-button") ??
                [],
        );
        if (buttons.length === 0) return;
        const active = document.activeElement;
        const current = active instanceof HTMLButtonElement ? buttons.indexOf(active) : -1;
        const delta = event.key === "ArrowDown" ? 1 : -1;
        const target =
            current === -1
                ? delta === 1
                    ? 0
                    : buttons.length - 1
                : Math.min(buttons.length - 1, Math.max(0, current + delta));
        event.preventDefault();
        if (target !== current) buttons[target]?.focus();
    };

    function jumpToLetter(letter: string) {
        const section = index.sections.find((entry) => entry.letter === letter);
        if (!section) return;
        const target = Math.floor(section.itemOffset / CONTACTS_PAGE_SIZE) + 1;
        if (target === currentPage) letterList.current?.jumpToLetter(letter);
        else {
            pendingJump.current = letter;
            goToPage(target);
        }
    }

    const selectedSource =
        integrationId === null
            ? null
            : (sources.find((source) => source.integration_id === integrationId) ?? null);
    const disconnected = selectedSource?.connection_state === "disconnected";
    const selectedContact =
        contactId === null
            ? null
            : (list.items.find(
                  (item): item is ContactItem => item !== null && item.id === contactId,
              ) ?? null);

    const sync = list.sync;
    const query = list.query;
    const hiddenCount = sync?.hidden ?? 0;
    const failed = !pageLoaded && (list.status === "error" || list.error !== null);
    const pending =
        !failed && (list.status === "loading" || (list.status === "ready" && list.total > 0 && !pageLoaded));
    const showSkeleton = retrying || pending;
    const showError = failed && !retrying;
    const unnamedCount = pageItems.filter(contactIsUnnamed).length;
    const showUnnamedHint =
        integrationId !== null &&
        pageLoaded &&
        unnamedCount >= CONTACTS_UNNAMED_HINT_MIN;
    const showHiddenNote = integrationId !== null && hiddenCount > 0 && !showUnnamedHint;
    const lastUpdated =
        sync?.last_completed_at !== null && sync?.last_completed_at !== undefined
            ? formatContactDateTime(sync.last_completed_at, locale)
            : "—";
    const headerCount = list.status === "ready" ? list.total : undefined;
    const countLabel =
        headerCount === undefined
            ? undefined
            : headerCount === 1
              ? t("contacts.totalOne", { count: headerCount })
              : t("contacts.totalMany", { count: headerCount });

    let content: ReactNode = null;
    if (showSkeleton) {
        content = <ContactListLoading rows={6} className="poph-contacts__skeleton" />;
    } else if (showError) {
        content = isOfflineFailure(list.error) ? (
            <ContactOfflineState onRetry={retryList} className="poph-contacts__state" />
        ) : (
            <ContactErrorState
                title={t("contacts.loadErrorTitle")}
                description={failureMessage(list.error) ?? t("contacts.loadError")}
                onRetry={retryList}
                className="poph-contacts__state"
            />
        );
    } else if (list.status === "ready") {
        if (list.total === 0) {
            if (query !== "") {
                content = (
                    <ContactNoResultsState
                        query={query}
                        onClear={clearSearch}
                        className="poph-contacts__state"
                    />
                );
            } else if (integrationId !== null && sync?.state === "syncing") {
                content = (
                    <ContactSyncingState rows={6} className="poph-contacts__skeleton" />
                );
            } else if (disconnected) {
                content = (
                    <ContactEmptyState
                        icon={<IconAlertCircle size={24} aria-hidden="true" />}
                        title={t("contacts.disconnectedTitle")}
                        description={t("contacts.disconnectedHint")}
                        action={canWrite && <SofaButton onClick={openChannels}>{t("contacts.reconnect")}</SofaButton>}
                    />
                );
            } else if (integrationId !== null) {
                content = (
                    <ContactEmptyChannelState
                        synced={sync?.state === "ok"}
                        onSync={canWrite ? () => void syncChannel() : undefined}
                        syncing={syncingRequest}
                        className="poph-contacts__state"
                    />
                );
            } else {
                content = <ContactEmptyOrgState className="poph-contacts__state" />;
            }
        } else {
            content = (
                <div className="poph-contacts__directory">
                    <div className="poph-contacts__body">
                        <div ref={tableRef} className="poph-contacts__table-wrap" onKeyDown={handleTableKeyDown}>
                            <ContactLetterList
                                key={currentPage}
                                ref={letterList}
                                orgId={orgId}
                                className="poph-contacts__scroll"
                                index={pageIndex}
                                items={pageItems}
                                selectedId={contactId}
                                onSelect={(item) => openContact(item.id)}
                                onCurrentLetterChange={setCurrentLetter}
                                ensureRange={ensurePageRange}
                                table={<ContactTable orgId={orgId} index={pageIndex} items={pageItems} onOpen={openContact} />}
                            />
                        </div>
                        <LetterIndex sections={index.sections} currentLetter={currentLetter} onJump={jumpToLetter} />
                    </div>
                    <div className="poph-contacts__footer">
                        <span>{countLabel}</span>
                            <SofaPagination
                                className="poph-contacts__pagination"
                                page={currentPage}
                                pageCount={pageCount}
                                onChange={goToPage}
                                labels={{
                                    previous: t("contacts.pagePrevious"),
                                    next: t("contacts.pageNext"),
                                    page: (current, count) =>
                                        t("contacts.pagePosition", {
                                            page: current,
                                            pageCount: count,
                                        }),
                                }}
                            />
                    </div>
                </div>
            );
        }
    }

    const modalTitle = selectedContact?.name ?? t("contacts.title");

    return (
        <div className="poph-contacts">
            <PageHeader
                title={t("contacts.title")}
                count={headerCount}
                countLabel={countLabel}
                actions={
                    canWrite ? (
                        <SofaButton
                            variant="primary"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={() => setStartOpen(true)}
                        >
                            {t("contacts.newConversation")}
                        </SofaButton>
                    ) : undefined
                }
            />

            {disconnected && (list.total > 0 || query !== "") && (
                <ContactChannelDisconnected
                    date={lastUpdated}
                    onReconnect={canWrite ? openChannels : undefined}
                    className="poph-contacts__banner"
                />
            )}
            {syncError !== null && (
                <SofaBanner tone="danger" className="poph-contacts__banner">
                    {syncError}
                </SofaBanner>
            )}
            {sync?.state === "syncing" && list.total > 0 && (
                <SofaBanner tone="info" className="poph-contacts__banner">
                    {t("contacts.syncing")}
                </SofaBanner>
            )}
            {sync?.state === "error" && (
                <SofaBanner tone="danger" className="poph-contacts__banner">
                    {t("contacts.stateError")}
                </SofaBanner>
            )}
            {sync?.state === "paused" && (
                <SofaBanner tone="warn" className="poph-contacts__banner">
                    {t("contacts.statePaused")}
                </SofaBanner>
            )}
            {showUnnamedHint && (
                <ContactManyUnnamedState
                    hidden={hiddenCount > 0 ? hiddenCount : undefined}
                    onReconnect={canWrite ? openChannels : undefined}
                    className="poph-contacts__banner"
                />
            )}
            {showHiddenNote && (
                <p className="poph-contacts__note">
                    {t(hiddenCount === 1 ? "contacts.hiddenOne" : "contacts.hiddenMany", {
                        count: hiddenCount,
                    })}
                </p>
            )}

            <div className="poph-contacts__toolbar">
                <SofaSearchField
                    label={t("contacts.searchLabel")}
                    value={queryInput}
                    onValueChange={updateQuery}
                    placeholder={t("contacts.searchPlaceholder")}
                    clearLabel={t("contacts.clearSearch")}
                    size="md"
                    className="poph-contacts__search"
                />
                {sourcesStatus === "error" ? (
                    <SofaBanner tone="danger" action={
                        <SofaButton variant="subtle" size="sm" onClick={() => setSourceRetry((value) => value + 1)}>{t("contacts.retry")}</SofaButton>
                    }>{t("contacts.sourcesError")}</SofaBanner>
                ) : (
                    <ContactSourcePicker sources={sources} selected={selectedSource}
                        loading={sourcesStatus === "loading"} onChange={changeSource} />
                )}
            </div>

            {content}

            <SofaModal
                open={contactId !== null}
                onOpenChange={(open) => {
                    if (!open) closeContact();
                }}
                title={modalTitle}
                closeLabel={t("contacts.closeDialog")}
                size="md"
                id="poph-contact-details-modal"
            >
                {contactId !== null && (
                    <ContactDetails
                        key={`${orgId}:${contactId}`}
                        orgId={orgId}
                        contactId={contactId}
                        canWrite={canWrite}
                        canConfigureChannels={canAdmin}
                        currentActorId={currentActorId}
                    />
                )}
            </SofaModal>

            <ActiveContactModal
                orgId={orgId}
                open={startOpen}
                onOpenChange={setStartOpen}
                canConfigureChannels={canAdmin}
                currentActorId={currentActorId}
            />
        </div>
    );
}

export function ContactsScreen() {
    const { orgId = "" } = useParams();
    return <ContactsScreenContent key={orgId} orgId={orgId} />;
}
