import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { SofaBanner, SofaConfirmDialog, SofaSkeleton } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    deleteItem,
    getGroup,
    linkGroup,
    listGroups,
    listItems,
    reindexAgent,
    unlinkGroup,
    type KnowledgeGroup,
    type KnowledgeItem,
} from "../../api/knowledge";
import { useI18n } from "../../i18n";
import { useAffordance } from "../../assistant";
import { useAgentWorkspace } from "../../components/agents/agentData";
import {
    KnowledgeSummary,
    type KnowledgeStatus,
} from "../../components/agents/knowledge/KnowledgeSummary";
import { GroupList } from "../../components/agents/knowledge/GroupList";
import { SnippetPanel } from "../../components/agents/knowledge/SnippetPanel";
import { SnippetDialog } from "../../components/agents/knowledge/SnippetDialog";
import { GroupDialog } from "../../components/agents/knowledge/GroupDialog";
import { LinkGroupsDialog } from "../../components/agents/knowledge/LinkGroupsDialog";
import { SiteLinkDialog } from "../../components/agents/knowledge/SiteLinkDialog";
import { UploadDrawer } from "../../components/agents/knowledge/UploadDrawer";
import "../../styles/agent-knowledge.css";

type Notice = { tone: "success" | "warn" | "danger" | "info"; title: string; body?: string };

export function AgentKnowledgeTab() {
    const { orgId, agentId, agent, groups, replaceGroups } = useAgentWorkspace();
    const { translate: t } = useI18n();

    const [counts, setCounts] = useState<Record<string, number>>({});
    const [countsVersion, setCountsVersion] = useState(0);
    const [groupsReady, setGroupsReady] = useState(false);
    const [groupsError, setGroupsError] = useState<string | null>(null);

    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [filter, setFilter] = useState("");
    const [items, setItems] = useState<KnowledgeItem[]>([]);
    const [itemsLoading, setItemsLoading] = useState(false);
    const [itemsError, setItemsError] = useState<string | null>(null);
    const [itemsVersion, setItemsVersion] = useState(0);

    const [snippetOpen, setSnippetOpen] = useState(false);
    const [snippetTarget, setSnippetTarget] = useState<KnowledgeItem | null>(null);
    const [groupOpen, setGroupOpen] = useState(false);
    const [linkOpen, setLinkOpen] = useState(false);
    const [siteOpen, setSiteOpen] = useState(false);
    const [uploadOpen, setUploadOpen] = useState(false);
    const [wantsSnippet, setWantsSnippet] = useState(false);

    const [deleteTarget, setDeleteTarget] = useState<KnowledgeItem | null>(null);
    const [deleting, setDeleting] = useState(false);
    const [unlinkTarget, setUnlinkTarget] = useState<KnowledgeGroup | null>(null);
    const [unlinking, setUnlinking] = useState(false);
    const [notice, setNotice] = useState<Notice | null>(null);
    const [reindexing, setReindexing] = useState(false);

    const describe = useCallback(
        (failure: unknown): string => {
            if (failure instanceof ApiError) {
                if (failure.status === 401) return t("agentKnowledgeTab.errorSignIn");
                return t("agentKnowledgeTab.apiError", {
                    message: failure.message,
                    code: failure.code,
                });
            }
            if (failure instanceof Error) return failure.message;
            return String(failure);
        },
        [t],
    );

    const knownAgents = useRef<Record<string, string[]>>({});

    const loadGroups = useCallback(async () => {
        try {
            const list = await listGroups(orgId);
            const detailed = await Promise.all(
                list.map(async (group) => {
                    try {
                        const full = await getGroup(orgId, group.id);
                        knownAgents.current[group.id] = full.agents ?? [];
                        return full;
                    } catch {
                        const agents = knownAgents.current[group.id];
                        return agents === undefined ? group : { ...group, agents };
                    }
                }),
            );
            replaceGroups(detailed);
            setGroupsError(null);
        } catch (failure) {
            setGroupsError(describe(failure));
        } finally {
            setGroupsReady(true);
        }
    }, [orgId, replaceGroups, describe]);

    useEffect(() => {
        void loadGroups();
    }, [loadGroups]);

    useEffect(() => {
        let alive = true;
        if (groups.length === 0) {
            setCounts({});
            return;
        }
        void Promise.all(
            groups.map(async (group) => {
                const list = await listItems(orgId, group.id).catch(() => []);
                return [group.id, list.length] as const;
            }),
        ).then((pairs) => {
            if (!alive) return;
            const next: Record<string, number> = {};
            for (const [id, count] of pairs) {
                next[id] = count;
            }
            setCounts(next);
        });
        return () => {
            alive = false;
        };
    }, [orgId, groups, countsVersion]);

    const linked = useMemo(
        () => groups.filter((group) => (group.agents ?? []).includes(agentId)),
        [groups, agentId],
    );
    const unlinked = useMemo(
        () => groups.filter((group) => !(group.agents ?? []).includes(agentId)),
        [groups, agentId],
    );

    const selected = useMemo(
        () => linked.find((group) => group.id === selectedId) ?? linked[0] ?? null,
        [linked, selectedId],
    );
    const selectedGroupId = selected?.id ?? null;

    useEffect(() => {
        setFilter("");
    }, [selectedGroupId]);

    useEffect(() => {
        if (selectedGroupId === null) {
            setItems([]);
            setItemsError(null);
            return;
        }
        let alive = true;
        setItemsLoading(true);
        setItemsError(null);
        listItems(orgId, selectedGroupId)
            .then(
                (list) => {
                    if (!alive) return;
                    setItems(list);
                    setCounts((current) => ({ ...current, [selectedGroupId]: list.length }));
                },
                (failure: unknown) => {
                    if (!alive) return;
                    setItems([]);
                    setItemsError(describe(failure));
                },
            )
            .finally(() => {
                if (alive) setItemsLoading(false);
            });
        return () => {
            alive = false;
        };
    }, [orgId, selectedGroupId, itemsVersion, describe]);

    const warnings = linked
        .map((group) => group.index_warning)
        .filter((warning): warning is string => typeof warning === "string" && warning !== "");

    const snippetsKnown = linked.every((group) => counts[group.id] !== undefined);
    const snippetTotal = linked.reduce((total, group) => total + (counts[group.id] ?? 0), 0);
    const status: KnowledgeStatus =
        linked.length === 0 ? "empty" : warnings.length > 0 ? "stale" : "ready";

    const openNewSnippet = () => {
        setSnippetTarget(null);
        setSnippetOpen(true);
    };

    const onSnippetSaved = (item: KnowledgeItem) => {
        setItems((current) => {
            const exists = current.some((candidate) => candidate.id === item.id);
            return exists
                ? current.map((candidate) => (candidate.id === item.id ? item : candidate))
                : [...current, item];
        });
        setCountsVersion((value) => value + 1);
        if (item.index_warning) void loadGroups();
        setNotice(null);
    };

    const removeSnippet = async () => {
        if (deleteTarget === null || selectedGroupId === null) return;
        setDeleting(true);
        try {
            await deleteItem(orgId, selectedGroupId, deleteTarget.id);
            setItems((current) => current.filter((item) => item.id !== deleteTarget.id));
            setDeleteTarget(null);
            setCountsVersion((value) => value + 1);
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("agentKnowledgeTab.deleteFailed"),
                body: describe(failure),
            });
            setDeleteTarget(null);
        } finally {
            setDeleting(false);
        }
    };

    const removeLink = async () => {
        if (unlinkTarget === null) return;
        setUnlinking(true);
        try {
            await unlinkGroup(orgId, agentId, unlinkTarget.id);
            setUnlinkTarget(null);
            setSelectedId(null);
            setNotice(null);
            await loadGroups();
            setCountsVersion((value) => value + 1);
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("agentKnowledgeTab.unlinkFailed"),
                body: describe(failure),
            });
            setUnlinkTarget(null);
        } finally {
            setUnlinking(false);
        }
    };

    const onGroupCreated = (group: KnowledgeGroup) => {
        setSelectedId(group.id);
        void (async () => {
            try {
                await linkGroup(orgId, agentId, group.id);
            } catch (failure) {
                setNotice({
                    tone: "danger",
                    title: t("agentKnowledgeTab.linkFailed"),
                    body: describe(failure),
                });
            }
            await loadGroups();
            setCountsVersion((value) => value + 1);
            if (wantsSnippet) {
                setWantsSnippet(false);
                setSnippetTarget(null);
                setSnippetOpen(true);
            }
        })();
    };

    const onGroupsLinked = (ids: string[]) => {
        if (ids.length > 0) setSelectedId(ids[0] ?? null);
        void loadGroups().then(() => setCountsVersion((value) => value + 1));
    };

    const runReindex = async () => {
        setReindexing(true);
        setNotice(null);
        try {
            const result = await reindexAgent(orgId, agentId);
            setNotice({
                tone: "success",
                title: t("agentKnowledgeTab.reindexDone"),
                body: t("agentKnowledgeTab.reindexReport", {
                    added: result.indexed.newItems,
                    changed: result.indexed.changedItems,
                    unchanged: result.indexed.unchangedItems,
                    removed: result.indexed.removedItems,
                }),
            });
            await loadGroups();
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("agentKnowledgeTab.reindexFailedTitle"),
                body:
                    failure instanceof ApiError && failure.code === "embedding_unavailable"
                        ? t("agentKnowledgeTab.embeddingUnavailable", {
                              message: failure.message,
                          })
                        : describe(failure),
            });
        } finally {
            setReindexing(false);
        }
    };

    const askQuestion = () => {
        if (selected === null) {
            setWantsSnippet(true);
            setGroupOpen(true);
            return;
        }
        openNewSnippet();
    };

    useAffordance({
        id: "knowledge.group",
        kind: "list",
        label: t("agentKnowledgeTab.linkedGroups"),
        total: groups.length,
        items: groups.map((group) => group.name),
        enabled: !groupsError,
    });

    useAffordance({
        id: "knowledge.item",
        kind: "list",
        label: t("agentKnowledgeTab.snippetsMany", { count: items.length }),
        total: items.length,
        items: items.map((item) => item.title),
        visible: selectedGroupId !== null,
        enabled: !itemsLoading && itemsError === null,
    });

    useAffordance({
        id: "knowledge.filter",
        kind: "text",
        label: t("agentKnowledgeTab.filterLabel"),
        value: filter,
        visible: selectedGroupId !== null,
        enabled: !itemsLoading,
        onChange: (value) => setFilter(String(value)),
    });

    useAffordance({
        id: "knowledge.link_group",
        kind: "button",
        label: t("agentKnowledgeTab.linkGroup"),
        onClick: () => setLinkOpen(true),
    });

    useAffordance({
        id: "knowledge.new_group",
        kind: "button",
        label: t("agentKnowledgeTab.addEmptyGroup"),
        onClick: () => {
            setWantsSnippet(false);
            setGroupOpen(true);
        },
    });

    useAffordance({
        id: "knowledge.new_item",
        kind: "button",
        label: t("agentKnowledgeTab.newSnippet"),
        enabled: selectedGroupId !== null,
        onClick: openNewSnippet,
    });

    useAffordance({
        id: "knowledge.upload",
        kind: "button",
        label: t("agentKnowledgeTab.addUpload"),
        onClick: () => setUploadOpen(true),
    });

    useAffordance({
        id: "knowledge.reindex",
        kind: "button",
        label: t("agentKnowledgeTab.reindex"),
        enabled: !reindexing,
        onClick: () => void runReindex(),
    });

    useAffordance({
        id: "knowledge.unlink_group",
        kind: "commit",
        label: t("agentKnowledgeTab.unlink"),
        visible: selected !== null,
        enabled: selected !== null && !unlinking,
        summary: t("agentKnowledgeTab.unlink"),
        commit: { risk: "R3", destructive: true },
    });

    useAffordance({
        id: "knowledge.delete_item",
        kind: "commit",
        label: t("agentKnowledgeTab.deleteConfirm"),
        visible: items.length > 0,
        enabled: !deleting,
        summary: t("agentKnowledgeTab.deleteConfirm"),
        commit: { risk: "R3", destructive: true },
    });

    if (!groupsReady) {
        return (
            <div className="poph-knw" aria-busy="true">
                <span className="sofa-visually-hidden">{t("common.loading")}</span>
                <SofaSkeleton height={56} radius="14px" />
                <div className="poph-knw__body">
                    <SofaSkeleton height={498} radius="14px" />
                    <SofaSkeleton height={498} radius="14px" />
                </div>
            </div>
        );
    }

    return (
        <div className="poph-knw">
            <KnowledgeSummary
                groupCount={linked.length}
                snippetCount={snippetTotal}
                snippetsKnown={snippetsKnown}
                status={status}
                reindexing={reindexing}
                onReindex={() => void runReindex()}
                onLink={() => setLinkOpen(true)}
                onUpload={() => setUploadOpen(true)}
                onSite={() => setSiteOpen(true)}
                onQuestion={askQuestion}
                onGroup={() => {
                    setWantsSnippet(false);
                    setGroupOpen(true);
                }}
            />

            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    title={notice.title}
                    dismissLabel={t("agentKnowledgeTab.noticeClose")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice.body}
                </SofaBanner>
            )}

            {notice === null && warnings.length > 0 && (
                <SofaBanner tone="warn" title={t("agentKnowledgeTab.staleTitle")}>
                    {warnings[0]}
                </SofaBanner>
            )}

            {groupsError !== null && (
                <SofaBanner tone="danger" title={t("agentKnowledgeTab.groupsErrorTitle")}>
                    {groupsError}
                </SofaBanner>
            )}

            <div className="poph-knw__body">
                <GroupList
                    groups={linked}
                    otherCount={unlinked.length}
                    selectedId={selectedGroupId}
                    counts={counts}
                    agentId={agentId}
                    agentName={agent?.name ?? ""}
                    libraryEmpty={groups.length === 0}
                    onSelect={setSelectedId}
                    onLink={() => setLinkOpen(true)}
                    onCreateGroup={() => {
                        setWantsSnippet(false);
                        setGroupOpen(true);
                    }}
                />
                <SnippetPanel
                    group={selected}
                    items={items}
                    loading={itemsLoading}
                    error={itemsError}
                    filter={filter}
                    onFilter={setFilter}
                    onRetry={() => setItemsVersion((value) => value + 1)}
                    onUnlink={() => {
                        if (selected !== null) setUnlinkTarget(selected);
                    }}
                    onNew={openNewSnippet}
                    onEdit={(item) => {
                        setSnippetTarget(item);
                        setSnippetOpen(true);
                    }}
                    onDelete={setDeleteTarget}
                    libraryEmpty={groups.length === 0}
                    onLink={() => setLinkOpen(true)}
                    onCreateGroup={() => {
                        setWantsSnippet(false);
                        setGroupOpen(true);
                    }}
                />
            </div>

            <SnippetDialog
                orgId={orgId}
                groupId={selectedGroupId}
                open={snippetOpen}
                item={snippetTarget}
                onClose={() => setSnippetOpen(false)}
                onSaved={onSnippetSaved}
            />

            <GroupDialog
                orgId={orgId}
                open={groupOpen}
                onClose={() => {
                    setGroupOpen(false);
                    setWantsSnippet(false);
                }}
                onCreated={onGroupCreated}
            />

            <LinkGroupsDialog
                orgId={orgId}
                agentId={agentId}
                open={linkOpen}
                groups={unlinked}
                counts={counts}
                onClose={() => setLinkOpen(false)}
                onLinked={onGroupsLinked}
            />

            <SiteLinkDialog open={siteOpen} onClose={() => setSiteOpen(false)} />

            <UploadDrawer
                orgId={orgId}
                agentId={agentId}
                open={uploadOpen}
                groups={linked}
                onClose={() => setUploadOpen(false)}
                onUploaded={(groupId) => {
                    if (groupId !== null) setSelectedId(groupId);
                    setItemsVersion((value) => value + 1);
                    setCountsVersion((value) => value + 1);
                    void loadGroups();
                }}
            />

            <SofaConfirmDialog
                open={deleteTarget !== null}
                onOpenChange={(next) => {
                    if (!next && !deleting) setDeleteTarget(null);
                }}
                title={t("agentKnowledgeTab.deleteTitle")}
                description={t("agentKnowledgeTab.deleteBody")}
                confirmLabel={t("agentKnowledgeTab.deleteConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("agentKnowledgeTab.snippetClose")}
                tone="danger"
                loading={deleting}
                onConfirm={() => void removeSnippet()}
            />

            <SofaConfirmDialog
                open={unlinkTarget !== null}
                onOpenChange={(next) => {
                    if (!next && !unlinking) setUnlinkTarget(null);
                }}
                title={t("agentKnowledgeTab.unlinkTitle")}
                description={t("agentKnowledgeTab.unlinkBody", {
                    name: unlinkTarget?.name ?? "",
                })}
                confirmLabel={t("agentKnowledgeTab.unlinkConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("agentKnowledgeTab.unlinkClose")}
                loading={unlinking}
                onConfirm={() => void removeLink()}
            />
        </div>
    );
}
