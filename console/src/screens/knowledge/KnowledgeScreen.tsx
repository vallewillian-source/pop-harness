import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
    IconChevronLeft,
    IconPlus,
    IconSearch,
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    deleteItem,
    reindexAgent,
    updateGroup,
    type KnowledgeGroup,
    type KnowledgeItem,
} from "../../api/knowledge";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../../components/shell/mode";
import { useSession } from "../../session/Session";
import { IconBookOpen, IconGlobe } from "../../components/shell/icons";
import { KnowledgeHeader } from "../../components/knowledge/KnowledgeHeader";
import { KnowledgeToolbar } from "../../components/knowledge/KnowledgeToolbar";
import { GroupListPanel, GroupListSkeleton } from "../../components/knowledge/GroupListPanel";
import { GroupDetail, GroupDetailSkeleton } from "../../components/knowledge/GroupDetail";
import { GroupsTable } from "../../components/knowledge/GroupsTable";
import { TechnicalIndex } from "../../components/knowledge/TechnicalIndex";
import { SnippetDrawer } from "../../components/knowledge/SnippetDrawer";
import { GroupDrawer, type GroupPrefill } from "../../components/knowledge/GroupDrawer";
import { LinksDrawer } from "../../components/knowledge/LinksDrawer";
import { UploadDrawer } from "../../components/knowledge/UploadDrawer";
import { SiteLinkDrawer } from "../../components/knowledge/SiteLinkDrawer";
import { DeleteGroupDialog } from "../../components/knowledge/DeleteGroupDialog";
import {
    ReindexDialog,
    type ReindexReport,
} from "../../components/knowledge/ReindexDialog";
import {
    EMPTY_FILTERS,
    filterRows,
    pendingAgentIds,
    useKnowledgeLibrary,
    type KnowledgeRow,
    type LibraryFilters,
} from "../../components/knowledge/libraryData";
import "../../styles/knowledge-library.css";

type Notice = {
    tone: "success" | "info" | "warn" | "danger";
    title: string;
    body?: string;
};

function failureText(failure: unknown): string {
    if (failure instanceof ApiError) {
        return `${failure.message} (${failure.code})`;
    }
    return failure instanceof Error ? failure.message : String(failure);
}

function useIsMobile(): boolean {
    const supported =
        typeof window !== "undefined" && typeof window.matchMedia === "function";
    const [mobile, setMobile] = useState(
        () => supported && window.matchMedia("(max-width: 780px)").matches,
    );
    useEffect(() => {
        if (!supported) return;
        const query = window.matchMedia("(max-width: 780px)");
        const sync = () => setMobile(query.matches);
        sync();
        query.addEventListener("change", sync);
        return () => query.removeEventListener("change", sync);
    }, [supported]);
    return mobile;
}

export function KnowledgeScreen() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const { session } = useSession();
    const mobile = useIsMobile();

    const library = useKnowledgeLibrary(orgId);
    const { rows, agents, groups, loading, error } = library;

    const org = session?.orgs.find((entry) => entry.id === orgId);
    const orgName = org?.name ?? "";
    const homePath = `/orgs/${encodeURIComponent(orgId)}/inicio`;

    const [filters, setFilters] = useState<LibraryFilters>(() => ({
        ...EMPTY_FILTERS,
        status: advanced ? "all" : "active",
    }));
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [mobileDetail, setMobileDetail] = useState(false);
    const [notice, setNotice] = useState<Notice | null>(null);

    const [uploadOpen, setUploadOpen] = useState(false);
    const [siteOpen, setSiteOpen] = useState(false);
    const [groupOpen, setGroupOpen] = useState(false);
    const [groupEditing, setGroupEditing] = useState<KnowledgeGroup | null>(null);
    const [groupPrefill, setGroupPrefill] = useState<GroupPrefill | null>(null);
    const [wantsSnippet, setWantsSnippet] = useState(false);
    const [snippetOpen, setSnippetOpen] = useState(false);
    const [snippetItem, setSnippetItem] = useState<KnowledgeItem | null>(null);
    const [snippetGroupId, setSnippetGroupId] = useState<string | null>(null);
    const [snippetTitle, setSnippetTitle] = useState("");
    const [linksOpen, setLinksOpen] = useState(false);
    const [deleteOpen, setDeleteOpen] = useState(false);
    const [deleteTarget, setDeleteTarget] = useState<KnowledgeItem | null>(null);
    const [deleting, setDeleting] = useState(false);
    const [reindexOpen, setReindexOpen] = useState(false);
    const [reindexScope, setReindexScope] = useState<KnowledgeRow | null>(null);
    const [reindexBusy, setReindexBusy] = useState(false);
    const [reindexProgress, setReindexProgress] = useState<{
        done: number;
        total: number;
    } | null>(null);
    const [reindexError, setReindexError] = useState<string | null>(null);
    const [reindexReport, setReindexReport] = useState<ReindexReport | null>(null);
    const [updatingSearch, setUpdatingSearch] = useState(false);

    useEffect(() => {
        setFilters((current) => {
            if (advanced) {
                return current.status === "active"
                    ? { ...current, status: "all" }
                    : current;
            }
            return current.status === "all" || current.status === "archived"
                ? { ...current, status: "active" }
                : current;
        });
    }, [advanced]);

    const filtered = useMemo(
        () => filterRows(rows, filters, advanced),
        [rows, filters, advanced],
    );

    useEffect(() => {
        if (filtered.length === 0) {
            if (selectedId !== null) setSelectedId(null);
            return;
        }
        if (!filtered.some((row) => row.group.id === selectedId)) {
            setSelectedId(filtered[0]?.group.id ?? null);
        }
    }, [filtered, selectedId]);

    const selected =
        filtered.find((row) => row.group.id === selectedId) ?? filtered[0] ?? null;
    const selectedRow = selected;
    const pending = rows.some((row) => row.warning !== null);
    const effectiveView = mobile ? "panel" : filters.view;

    const changeFilters = (change: Partial<LibraryFilters>) => {
        setFilters((current) => ({ ...current, ...change }));
    };

    const clearFilters = () => {
        setFilters({
            ...EMPTY_FILTERS,
            status: advanced ? "all" : "active",
            view: filters.view,
        });
        setMobileDetail(false);
    };

    const copyText = async (value: string, title: string) => {
        try {
            if (navigator.clipboard?.writeText === undefined) {
                throw new Error("clipboard unavailable");
            }
            await navigator.clipboard.writeText(value);
            setNotice({ tone: "success", title });
        } catch {
            setNotice({ tone: "danger", title: t("library.copyFailed") });
        }
    };

    const openNewGroup = (prefill: GroupPrefill | null = null, thenSnippet = false) => {
        setGroupEditing(null);
        setGroupPrefill(prefill);
        setWantsSnippet(thenSnippet);
        setGroupOpen(true);
    };

    const openNewSnippet = (item: KnowledgeItem | null, initialTitle = "") => {
        if (groups.length === 0) {
            openNewGroup(
                {
                    name: t("library.suggestionFaqTitle"),
                    description: t("library.suggestionFaqBody"),
                },
                true,
            );
            return;
        }
        setSnippetItem(item);
        setSnippetGroupId(item?.group_id ?? selectedRow?.group.id ?? groups[0]?.id ?? null);
        setSnippetTitle(initialTitle);
        setSnippetOpen(true);
    };

    const onGroupCreated = (group: KnowledgeGroup, warning: string | null) => {
        library.noteWarning(group.id, warning);
        library.replaceGroup({ ...group, agents: [] });
        setSelectedId(group.id);
        setMobileDetail(true);
        setNotice({ tone: "success", title: t("library.groupCreatedNotice") });
        library.refresh();
        if (wantsSnippet) {
            setWantsSnippet(false);
            const groupId = group.id;
            window.setTimeout(() => {
                setSnippetItem(null);
                setSnippetGroupId(groupId);
                setSnippetTitle("");
                setSnippetOpen(true);
            }, 0);
        }
    };

    const onGroupUpdated = (group: KnowledgeGroup) => {
        library.replaceGroup({
            ...group,
            agents:
                rows.find((row) => row.group.id === group.id)?.group.agents ??
                group.agents,
        });
        setNotice({ tone: "success", title: t("library.groupUpdatedNotice") });
        library.refresh();
    };

    const onSnippetSaved = (groupId: string, item: KnowledgeItem) => {
        library.replaceItem(groupId, item);
        if (item.index_warning === null || item.index_warning === undefined) {
            setNotice({ tone: "success", title: t("library.snippetSavedNotice") });
        }
        library.refresh();
    };

    const removeSnippet = async () => {
        if (deleteTarget === null || selectedRow === null) return;
        setDeleting(true);
        try {
            await deleteItem(orgId, selectedRow.group.id, deleteTarget.id);
            library.removeItem(selectedRow.group.id, deleteTarget.id);
            setDeleteTarget(null);
            setNotice({ tone: "success", title: t("library.snippetDeletedNotice") });
            library.refresh();
        } catch (failure) {
            setDeleteTarget(null);
            setNotice({
                tone: "danger",
                title: t("knowledge.itemDeleteErrorTitle"),
                body: failureText(failure),
            });
        } finally {
            setDeleting(false);
        }
    };

    const archiveGroup = async (row: KnowledgeRow) => {
        const next = row.group.status === "archived" ? "active" : "archived";
        try {
            const changed = await updateGroup(orgId, row.group.id, row.group.version, {
                status: next,
            });
            library.replaceGroup({ ...changed, agents: row.group.agents });
            setNotice({
                tone: "success",
                title:
                    next === "archived"
                        ? t("library.archivedNotice")
                        : t("library.unarchivedNotice"),
            });
            library.refresh();
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("knowledge.saveFailedTitle"),
                body: failureText(failure),
            });
        }
    };

    const openReindex = (row: KnowledgeRow | null) => {
        setReindexScope(row);
        setReindexOpen(true);
        setReindexBusy(false);
        setReindexProgress(null);
        setReindexError(null);
        setReindexReport(null);
    };

    const scopeRows = (row: KnowledgeRow | null): KnowledgeRow[] =>
        row === null ? rows.filter((entry) => entry.group.status === "active") : [row];

    const scopeAgentIds = (list: KnowledgeRow[]): string[] => {
        const ids = new Set<string>();
        for (const row of list) {
            for (const id of row.group.agents ?? []) ids.add(id);
        }
        return [...ids];
    };

    const reindexSummaryRows = scopeRows(reindexScope);
    const reindexSummaryIds = scopeAgentIds(reindexSummaryRows);
    const reindexSummary = {
        groups: reindexSummaryRows.length,
        snippets: reindexSummaryRows.reduce((total, row) => total + row.snippets, 0),
        agents: reindexSummaryIds.length,
    };

    const runReindex = async () => {
        const targetRows = scopeRows(reindexScope);
        const ids = scopeAgentIds(targetRows);
        if (ids.length === 0) {
            setReindexError(t("library.reindexNoAgents"));
            return;
        }
        setReindexBusy(true);
        setReindexError(null);
        setReindexReport(null);
        setReindexProgress({ done: 0, total: ids.length });
        const total: ReindexReport = {
            added: 0,
            changed: 0,
            unchanged: 0,
            removed: 0,
        };
        try {
            for (const [index, agentId] of ids.entries()) {
                const result = await reindexAgent(orgId, agentId);
                total.added += result.indexed.newItems;
                total.changed += result.indexed.changedItems;
                total.unchanged += result.indexed.unchangedItems;
                total.removed += result.indexed.removedItems;
                setReindexProgress({ done: index + 1, total: ids.length });
            }
            setReindexReport(total);
            library.clearWarnings();
            library.refresh();
        } catch (failure) {
            setReindexError(
                failure instanceof ApiError && failure.code === "embedding_unavailable"
                    ? t("library.reindexEmbeddingUnavailable")
                    : failureText(failure),
            );
        } finally {
            setReindexBusy(false);
            setReindexProgress(null);
        }
    };

    const updateSearch = async () => {
        const ids = pendingAgentIds(rows);
        if (ids.length === 0) {
            setNotice({ tone: "info", title: t("library.reindexGroupNothing") });
            return;
        }
        setUpdatingSearch(true);
        setNotice({ tone: "info", title: t("library.indexUpdating") });
        try {
            for (const agentId of ids) {
                await reindexAgent(orgId, agentId);
            }
            setNotice({ tone: "success", title: t("library.indexUpdated") });
            library.clearWarnings();
            library.refresh();
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("library.reindexFailed"),
                body:
                    failure instanceof ApiError && failure.code === "embedding_unavailable"
                        ? t("library.reindexEmbeddingUnavailable")
                        : failureText(failure),
            });
        } finally {
            setUpdatingSearch(false);
        }
    };

    const selectGroup = (id: string) => {
        setSelectedId(id);
        setMobileDetail(true);
    };

    const openFromTable = (row: KnowledgeRow) => {
        setSelectedId(row.group.id);
        setFilters((current) => ({ ...current, view: "panel" }));
        setMobileDetail(true);
    };

    const openGroupEditor = (row: KnowledgeRow) => {
        setGroupEditing(row.group);
        setGroupPrefill(null);
        setWantsSnippet(false);
        setGroupOpen(true);
    };

    const usageAgent =
        filters.usage !== "all" && filters.usage !== "none"
            ? agents.find((agent) => agent.id === filters.usage)
            : undefined;

    const emptyBody =
        usageAgent !== undefined
            ? t("library.filterEmptyBody", { agent: usageAgent.name })
            : t("library.filterEmptyBodyPlain");

    if (loading && rows.length === 0) {
        return (
            <div className="poph-klib">
                <KnowledgeHeader
                    orgName={orgName}
                    total={0}
                    onUpload={() => setUploadOpen(true)}
                    onSite={() => setSiteOpen(true)}
                    onQuestion={() => openNewSnippet(null)}
                    onEmptyGroup={() => openNewGroup()}
                    onNewGroup={() => openNewGroup()}
                />
                <div className="poph-klib-loading" aria-busy="true">
                    <span className="sofa-visually-hidden">{t("common.loading")}</span>
                    <div className="poph-klib-loading__bar">
                        <SofaSkeleton width={226} height={36} radius="8px" />
                        <SofaSkeleton width={132} height={32} radius="8px" />
                        <SofaSkeleton width={148} height={32} radius="8px" />
                        <SofaSkeleton width={88} height={32} radius="8px" />
                        <SofaSkeleton width={220} height={12} radius="4px" />
                    </div>
                    <div className="poph-klib-loading__body">
                        <GroupListSkeleton />
                        <GroupDetailSkeleton />
                    </div>
                </div>
            </div>
        );
    }

    return (
        <div
            className={
                mobile && mobileDetail ? "poph-klib poph-klib--detail" : "poph-klib"
            }
        >
            <KnowledgeHeader
                orgName={orgName}
                total={rows.length}
                onUpload={() => setUploadOpen(true)}
                onSite={() => setSiteOpen(true)}
                onQuestion={() => openNewSnippet(null)}
                onEmptyGroup={() => openNewGroup()}
                onNewGroup={() => openNewGroup()}
            />

            {error !== null && (
                <SofaCard padding="lg" className="poph-klib-error">
                    <SofaErrorState
                        title={t("library.loadErrorTitle")}
                        description={t("library.loadErrorBody")}
                        details={advanced ? failureText(error) : undefined}
                        retry={{
                            label: t("library.retry"),
                            onClick: library.reload,
                        }}
                        action={
                            <SofaButton
                                variant="secondary"
                                onClick={() => navigate(homePath)}
                            >
                                {t("library.backHome")}
                            </SofaButton>
                        }
                    />
                </SofaCard>
            )}

            {error === null && rows.length === 0 && (
                <SofaCard padding="none" className="poph-klib-empty">
                    <div className="poph-klib-empty__icon">
                        <IconBookOpen size={22} aria-hidden="true" />
                    </div>
                    <h2 className="poph-klib-empty__title">{t("library.emptyTitle")}</h2>
                    <p className="poph-klib-empty__body">{t("library.emptyBody")}</p>
                    <div className="poph-klib-empty__actions">
                        <SofaButton
                            variant="primary"
                            icon={<IconUpload size={14} aria-hidden="true" />}
                            onClick={() => setUploadOpen(true)}
                        >
                            {t("library.emptyUpload")}
                        </SofaButton>
                        <SofaButton
                            variant="secondary"
                            icon={<IconGlobe size={14} aria-hidden="true" />}
                            onClick={() => setSiteOpen(true)}
                        >
                            {t("library.emptySite")}
                        </SofaButton>
                        <SofaButton
                            variant="secondary"
                            onClick={() => openNewSnippet(null)}
                        >
                            {t("library.emptyQuestion")}
                        </SofaButton>
                    </div>
                    <div className="poph-klib-empty__suggestions">
                        {[
                            {
                                title: t("library.suggestionPoliciesTitle"),
                                body: t("library.suggestionPoliciesBody"),
                            },
                            {
                                title: t("library.suggestionPricesTitle"),
                                body: t("library.suggestionPricesBody"),
                            },
                            {
                                title: t("library.suggestionFaqTitle"),
                                body: t("library.suggestionFaqBody"),
                            },
                        ].map((suggestion) => (
                            <button
                                key={suggestion.title}
                                type="button"
                                className="poph-klib-empty__suggestion"
                                onClick={() =>
                                    openNewGroup({
                                        name: suggestion.title,
                                        description: suggestion.body,
                                    })
                                }
                            >
                                <span className="poph-klib-empty__suggestion-title">
                                    {suggestion.title}
                                </span>
                                <span className="poph-klib-empty__suggestion-body">
                                    {suggestion.body}
                                </span>
                            </button>
                        ))}
                    </div>
                </SofaCard>
            )}

            {error === null && rows.length > 0 && (
                <>
                    <KnowledgeToolbar
                        filters={filters}
                        advanced={advanced}
                        rows={rows}
                        filtered={filtered}
                        agents={agents}
                        pending={pending}
                        onChange={changeFilters}
                    />

                    {notice !== null && (
                        <SofaBanner
                            tone={notice.tone}
                            title={notice.title}
                            dismissLabel={t("library.dismiss")}
                            onDismiss={() => setNotice(null)}
                            className="poph-klib-notice"
                        >
                            {notice.body}
                        </SofaBanner>
                    )}

                    {pending && (
                        <SofaBanner
                            tone="warn"
                            title={t("library.indexPendingTitle")}
                            className="poph-klib-pending"
                            action={
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    loading={updatingSearch}
                                    onClick={() => void updateSearch()}
                                >
                                    {t("library.indexPendingAction")}
                                </SofaButton>
                            }
                        >
                            {t("library.indexPendingBody")}
                        </SofaBanner>
                    )}

                    {advanced && (
                        <TechnicalIndex
                            rows={rows}
                            onCopyCli={() =>
                                void copyText(
                                    `poph kb reindex --org ${org?.slug ?? orgId}`,
                                    t("library.copyCliDone"),
                                )
                            }
                            onReindex={() => openReindex(null)}
                        />
                    )}

                    {filtered.length === 0 ? (
                        <SofaCard padding="none" className="poph-klib-empty">
                            <div className="poph-klib-empty__icon">
                                <IconSearch size={22} aria-hidden="true" />
                            </div>
                            <h2 className="poph-klib-empty__title">
                                {filters.search !== ""
                                    ? t("library.filterEmptyTitle", {
                                          term: filters.search,
                                      })
                                    : t("library.filterEmptyTitleNoTerm")}
                            </h2>
                            <p className="poph-klib-empty__body">{emptyBody}</p>
                            <div className="poph-klib-empty__actions">
                                <SofaButton variant="primary" onClick={clearFilters}>
                                    {t("library.clearFilters")}
                                </SofaButton>
                                {filters.search !== "" && (
                                    <SofaButton
                                        variant="secondary"
                                        icon={<IconPlus size={14} aria-hidden="true" />}
                                        onClick={() =>
                                            openNewSnippet(null, filters.search)
                                        }
                                    >
                                        {t("library.newSnippetOn", {
                                            term: filters.search,
                                        })}
                                    </SofaButton>
                                )}
                            </div>
                        </SofaCard>
                    ) : effectiveView === "table" ? (
                        <GroupsTable
                            orgId={orgId}
                            rows={filtered}
                            totalGroups={rows.length}
                            totalSnippets={rows.reduce(
                                (total, row) => total + row.snippets,
                                0,
                            )}
                            advanced={advanced}
                            onOpen={openFromTable}
                            onEdit={openGroupEditor}
                            onCopy={(row) =>
                                void copyText(row.group.id, t("library.copyGroupIdDone"))
                            }
                            onArchive={(row) => void archiveGroup(row)}
                            onReindex={(row) => openReindex(row)}
                            onDelete={(row) => {
                                setSelectedId(row.group.id);
                                setDeleteOpen(true);
                            }}
                            onClearFilters={clearFilters}
                        />
                    ) : (
                        <div
                            className={
                                mobile && mobileDetail
                                    ? "poph-klib-body poph-klib-body--detail"
                                    : "poph-klib-body"
                            }
                        >
                            {mobile && mobileDetail && selectedRow !== null && (
                                <div className="poph-klib-mobilebar">
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        icon={
                                            <IconChevronLeft
                                                size={14}
                                                aria-hidden="true"
                                            />
                                        }
                                        onClick={() => setMobileDetail(false)}
                                    >
                                        {t("library.backToGroups")}
                                    </SofaButton>
                                </div>
                            )}
                            <GroupListPanel
                                orgId={orgId}
                                rows={filtered}
                                selectedId={selectedRow?.group.id ?? null}
                                advanced={advanced}
                                onSelect={selectGroup}
                            />
                            <GroupDetail
                                orgId={orgId}
                                row={selectedRow}
                                filters={filters}
                                advanced={advanced}
                                onSnippetFilter={(value) =>
                                    changeFilters({ snippetFilter: value })
                                }
                                onClearSnippetFilter={() =>
                                    changeFilters({ snippetFilter: "" })
                                }
                                actions={{
                                    editGroup: () => {
                                        if (selectedRow !== null)
                                            openGroupEditor(selectedRow);
                                    },
                                    newSnippet: () => openNewSnippet(null),
                                    manageLinks: () => setLinksOpen(true),
                                    editSnippet: (id) => {
                                        const item =
                                            selectedRow?.items.find(
                                                (entry) => entry.id === id,
                                            ) ?? null;
                                        openNewSnippet(item);
                                    },
                                    deleteSnippet: (id) => {
                                        const item =
                                            selectedRow?.items.find(
                                                (entry) => entry.id === id,
                                            ) ?? null;
                                        setDeleteTarget(item);
                                    },
                                    reindexGroup: () => {
                                        if (selectedRow !== null)
                                            openReindex(selectedRow);
                                    },
                                    copyId: () => {
                                        if (selectedRow !== null)
                                            void copyText(
                                                selectedRow.group.id,
                                                t("library.copyGroupIdDone"),
                                            );
                                    },
                                    archiveGroup: () => {
                                        if (selectedRow !== null)
                                            void archiveGroup(selectedRow);
                                    },
                                    deleteGroup: () => setDeleteOpen(true),
                                }}
                            />
                        </div>
                    )}
                </>
            )}

            <UploadDrawer
                orgId={orgId}
                open={uploadOpen}
                groups={groups}
                agents={agents}
                defaultGroupId={selectedRow?.group.id ?? null}
                onClose={() => setUploadOpen(false)}
                onUploaded={(groupId, warning) => {
                    if (groupId !== null) {
                        library.noteWarning(groupId, warning);
                        setSelectedId(groupId);
                        setMobileDetail(true);
                    }
                    library.refresh();
                }}
            />

            <SiteLinkDrawer
                open={siteOpen}
                onClose={() => setSiteOpen(false)}
                onUploadInstead={() => {
                    setSiteOpen(false);
                    setUploadOpen(true);
                }}
            />

            <GroupDrawer
                orgId={orgId}
                open={groupOpen}
                group={groupEditing}
                prefill={groupPrefill}
                agents={agents}
                onClose={() => {
                    setGroupOpen(false);
                    setGroupEditing(null);
                    setGroupPrefill(null);
                    setWantsSnippet(false);
                }}
                onCreated={onGroupCreated}
                onUpdated={onGroupUpdated}
            />

            <SnippetDrawer
                orgId={orgId}
                groups={groups}
                open={snippetOpen}
                groupId={snippetGroupId}
                item={snippetItem}
                initialTitle={snippetTitle}
                advanced={advanced}
                onClose={() => setSnippetOpen(false)}
                onSaved={onSnippetSaved}
            />

            <LinksDrawer
                orgId={orgId}
                open={linksOpen}
                row={selectedRow}
                agents={agents}
                onClose={() => setLinksOpen(false)}
                onSaved={() => {
                    setNotice({ tone: "success", title: t("library.linksSaved") });
                    library.refresh();
                }}
                onWarning={(warning) => {
                    if (selectedRow !== null) {
                        library.noteWarning(selectedRow.group.id, warning);
                    }
                }}
            />

            <DeleteGroupDialog
                orgId={orgId}
                open={deleteOpen}
                row={selectedRow}
                onClose={() => setDeleteOpen(false)}
                onDeleted={(id) => {
                    library.removeGroup(id);
                    setNotice({ tone: "success", title: t("library.groupDeletedNotice") });
                    library.refresh();
                }}
            />

            <ReindexDialog
                open={reindexOpen}
                all={reindexScope === null}
                summary={reindexSummary}
                busy={reindexBusy}
                progress={reindexProgress}
                error={reindexError}
                report={reindexReport}
                onClose={() => setReindexOpen(false)}
                onConfirm={() => void runReindex()}
            />

            <SofaConfirmDialog
                open={deleteTarget !== null}
                onOpenChange={(next) => {
                    if (!next && !deleting) setDeleteTarget(null);
                }}
                title={t("library.deleteSnippetTitle")}
                description={t("library.deleteSnippetBody", {
                    title: deleteTarget?.title ?? "",
                })}
                confirmLabel={t("library.deleteSnippetConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("library.deleteClose")}
                tone="danger"
                loading={deleting}
                onConfirm={() => void removeSnippet()}
            />
        </div>
    );
}
