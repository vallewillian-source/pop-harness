import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { SofaBanner, SofaConfirmDialog, SofaErrorState } from "@sofacoding/sofa-ui";
import { deleteAgent, patchAgentsAvatars, updateAgent, type Agent } from "../../api/agents";
import { ORG_EVENT_AGENT_AVATAR, parseAgentAvatarEvent } from "../../api/events";
import { invalidateAgentAvatar } from "../../api/agentAvatars";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useConsoleMode } from "../../components/shell/mode";
import { useAgentsOverview } from "../../components/agents/agentData";
import { AgentsPageHeader } from "../../components/agents/list/AgentsPageHeader";
import { AgentsToolbar } from "../../components/agents/list/AgentsToolbar";
import { AgentsTable, AgentsTableSkeleton } from "../../components/agents/list/AgentsTable";
import { AgentsEmpty } from "../../components/agents/list/AgentsEmpty";
import { useKnowledgeCounts } from "../../components/agents/list/useKnowledgeCounts";
import {
    channelKeyOf,
    channelLabelOf,
    departmentName,
    matchesFilter,
    type AgentRow,
    type AgentsFilter,
} from "../../components/agents/list/agentsListModel";
import "../../styles/agents-list.css";

const CLEARED_FILTER: AgentsFilter = {
    search: "",
    status: "all",
    channel: "all",
    activeOnly: false,
};

const DEFAULT_FILTER: AgentsFilter = { ...CLEARED_FILTER, activeOnly: true };

function failureText(failure: unknown): string {
    return failure instanceof Error ? failure.message : "";
}

export function AgentsList() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate } = useI18n();
    const { advanced } = useConsoleMode();
    const { canWrite } = useSession();
    const { agents, groups, departments, integrations, loading, error, reload } =
        useAgentsOverview(orgId);

    const [list, setList] = useState<Agent[]>([]);
    const [filter, setFilter] = useState<AgentsFilter>(DEFAULT_FILTER);
    const [busyId, setBusyId] = useState<string | null>(null);
    const [actionError, setActionError] = useState("");
    const [copiedId, setCopiedId] = useState("");
    const [pendingDelete, setPendingDelete] = useState<Agent | null>(null);
    const [deleting, setDeleting] = useState(false);

    useEffect(() => {
        setList(agents);
    }, [agents]);

    useOrgEvents(orgId || null, {
        loadUnread: false,
        onEvent: (event) => {
            if (event.kind !== ORG_EVENT_AGENT_AVATAR) return;
            const ref = parseAgentAvatarEvent(event);
            if (ref === null) return;
            invalidateAgentAvatar(orgId, ref.agentId);
            setList((current) =>
                patchAgentsAvatars(current, ref.agentId, ref.avatarVersion, ref.avatarBorderColor),
            );
        },
    });

    const linkedGroups = useMemo(() => {
        const ids = new Set(list.map((agent) => agent.id));
        return groups.filter((group) => (group.agents ?? []).some((id) => ids.has(id)));
    }, [groups, list]);

    const counts = useKnowledgeCounts(orgId, linkedGroups);

    const rows = useMemo<AgentRow[]>(
        () =>
            list.map((agent) => {
                const linked = groups.filter((group) =>
                    (group.agents ?? []).includes(agent.id),
                );
                const values = linked.map((group) => counts[group.id]);
                const snippets = values.reduce<number>(
                    (sum, value) => (value !== undefined && value > 0 ? sum + value : sum),
                    0,
                );
                return {
                    agent,
                    channelKey: channelKeyOf(integrations[agent.id] ?? []),
                    channelLabel: channelLabelOf(integrations[agent.id] ?? []),
                    department: departmentName(departments, agent.default_department_id),
                    groups: linked.length,
                    snippets,
                    knowledgePending: values.some((value) => value === undefined),
                    knowledgeUnknown: values.some((value) => value === -1),
                };
            }),
        [list, groups, counts, integrations, departments],
    );

    const filtered = useMemo(
        () => rows.filter((row) => matchesFilter(row, filter)),
        [rows, filter],
    );

    const orgBase = `/orgs/${encodeURIComponent(orgId)}`;

    const copyId = (agent: Agent) => {
        if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) return;
        navigator.clipboard.writeText(agent.id).then(
            () => {
                setCopiedId(agent.id);
                window.setTimeout(() => setCopiedId(""), 2000);
            },
            () => setCopiedId(""),
        );
    };

    const toggleStatus = async (agent: Agent) => {
        if (busyId !== null) return;
        setBusyId(agent.id);
        setActionError("");
        try {
            const next = await updateAgent(orgId, agent.id, agent.version, {
                status: agent.status === "active" ? "inactive" : "active",
            });
            setList((current) =>
                current.map((item) => (item.id === next.id ? next : item)),
            );
        } catch (failure) {
            setActionError(failureText(failure));
        } finally {
            setBusyId(null);
        }
    };

    const remove = async () => {
        if (pendingDelete === null || deleting) return;
        const target = pendingDelete;
        setDeleting(true);
        setActionError("");
        try {
            await deleteAgent(orgId, target.id);
            setList((current) => current.filter((item) => item.id !== target.id));
            setPendingDelete(null);
        } catch (failure) {
            setActionError(failureText(failure));
        } finally {
            setDeleting(false);
        }
    };

    const hasAgents = rows.length > 0;
    const showToolbar = loading || hasAgents;
    const emptyView = error === null && !loading && !hasAgents;

    return (
        <div className={emptyView ? "poph-al poph-al--empty" : "poph-al"}>
            <AgentsPageHeader
                total={rows.length}
                onNew={() => navigate(`${orgBase}/agents/new`)}
                canCreate={canWrite}
            />
            {actionError !== "" && (
                <SofaBanner
                    tone="danger"
                    title={translate("assistantsScreen.actionErrorTitle")}
                    dismissLabel={translate("assistantsScreen.dismiss")}
                    onDismiss={() => setActionError("")}
                >
                    {actionError}
                </SofaBanner>
            )}
            {showToolbar && (
                <AgentsToolbar filter={filter} onChange={setFilter} />
            )}
            {error !== null && rows.length === 0 ? (
                <SofaErrorState
                    className="poph-al-error"
                    title={translate("assistantsScreen.loadErrorTitle")}
                    description={translate("assistantsScreen.loadErrorDescription")}
                    details={failureText(error)}
                    retry={{ label: translate("assistantsScreen.retry"), onClick: reload }}
                />
            ) : loading && rows.length === 0 ? (
                <AgentsTableSkeleton advanced={advanced} />
            ) : hasAgents ? (
                <AgentsTable
                    orgId={orgId}
                    rows={filtered}
                    total={rows.length}
                    advanced={advanced}
                    busyId={busyId}
                    onCopyId={copyId}
                    onToggleStatus={(agent) => void toggleStatus(agent)}
                    onDelete={(agent) => setPendingDelete(agent)}
                    onClearFilters={() => setFilter(CLEARED_FILTER)}
                    canWrite={canWrite}
                />
            ) : (
                <AgentsEmpty orgId={orgId} canCreate={canWrite} />
            )}
            <span className="poph-al-sr" role="status" aria-live="polite">
                {copiedId === "" ? "" : translate("assistantsScreen.copiedId")}
            </span>
            <SofaConfirmDialog
                open={pendingDelete !== null}
                onOpenChange={(open) => {
                    if (!deleting && !open) setPendingDelete(null);
                }}
                title={translate("assistantsScreen.deleteTitle", {
                    name: pendingDelete?.name ?? "",
                })}
                description={translate("assistantsScreen.deleteBody")}
                confirmLabel={translate("assistantsScreen.deleteConfirm")}
                cancelLabel={translate("common.cancel")}
                closeLabel={translate("assistantsScreen.deleteClose")}
                tone="danger"
                loading={deleting}
                onConfirm={() => void remove()}
            />
        </div>
    );
}
