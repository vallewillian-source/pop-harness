import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { IconPlus, SofaBanner, SofaButton } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    updateStructure,
    type Department,
} from "../../api/structure";
import type { Agent } from "../../api/agents";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../../components/shell/mode";
import { useSession } from "../../session/Session";
import { TeamHeader } from "../../components/team/TeamHeader";
import { TeamToolbar } from "../../components/team/TeamToolbar";
import { TeamTable } from "../../components/team/TeamTable";
import { TeamCards } from "../../components/team/TeamCards";
import { DepartmentDrawer } from "../../components/team/DepartmentDrawer";
import { DeleteDepartmentDialog } from "../../components/team/DeleteDepartmentDialog";
import {
    TeamEmpty,
    TeamError,
    TeamFilteredEmpty,
    TeamSkeleton,
} from "../../components/team/TeamStates";
import {
    buildDepartmentRows,
    departmentCounts,
    emptyTeamFilters,
    useTeamData,
    visibleDepartments,
    type DepartmentRow,
    type TeamFilters,
} from "../../components/team/teamData";
import "../../styles/team.css";

type Notice = {
    tone: "success" | "info" | "warn" | "danger";
    title: string;
    body?: string;
};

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

function failureText(failure: unknown, fallback: string): string {
    if (failure instanceof ApiError) return failure.message;
    if (failure instanceof Error && failure.message !== "") return failure.message;
    return fallback;
}

export function TeamScreen() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const { session } = useSession();
    const mobile = useIsMobile();
    const data = useTeamData(orgId);

    const orgName = session?.orgs.find((org) => org.id === orgId)?.name ?? "";
    const base = `/orgs/${encodeURIComponent(orgId)}`;

    const [filters, setFilters] = useState<TeamFilters>(() =>
        emptyTeamFilters(advanced),
    );
    const [notice, setNotice] = useState<Notice | null>(null);
    const [drawerOpen, setDrawerOpen] = useState(false);
    const [editing, setEditing] = useState<Department | null>(null);
    const [toDelete, setToDelete] = useState<Department | null>(null);

    useEffect(() => {
        if (advanced) return;
        setFilters((current) =>
            current.status === "archived" ? { ...current, status: "active" } : current,
        );
    }, [advanced]);

    const scope = useMemo(
        () =>
            advanced
                ? data.departments
                : data.departments.filter(
                      (department) => department.status !== "archived",
                  ),
        [data.departments, advanced],
    );

    const filtered = useMemo(
        () =>
            visibleDepartments(data.departments, data.agents, filters, advanced),
        [data.departments, data.agents, filters, advanced],
    );

    const rows = useMemo(
        () => buildDepartmentRows(filtered, data.agents),
        [filtered, data.agents],
    );

    const counts = departmentCounts(scope, filtered, filters);
    const summary = t(
        counts.active ? "team.summaryActive" : "team.summary",
        { shown: counts.shown, total: counts.total },
    );
    const footer = t("team.footer", {
        shown: filtered.length,
        total: counts.total,
    });

    const headerTotal = advanced
        ? data.departments.length
        : data.departments.filter((department) => department.status === "active")
              .length;

    const memberNames = useMemo(
        () => [
            ...new Set((data.agents ?? []).map((agent) => agent.name.trim()).filter(Boolean)),
        ],
        [data.agents],
    );
    const roleItems = useMemo(() => {
        const items: string[] = [];
        for (const agent of data.agents ?? []) {
            if (agent.default_department_id !== null) items.push(`${agent.name} · default`);
            if (agent.human_handoff_department_id !== null) items.push(`${agent.name} · handoff`);
        }
        return items;
    }, [data.agents]);

    useAffordance({
        id: "team.member",
        kind: "list",
        label: t("team.columnAgents"),
        items: memberNames,
        total: memberNames.length,
        visible: memberNames.length > 0,
    });

    useAffordance({
        id: "team.role",
        kind: "list",
        label: t("team.sectionAgents"),
        items: roleItems,
        total: roleItems.length,
        visible: roleItems.length > 0,
    });

    useAffordance({
        id: "team.remove",
        kind: "commit",
        label: t("team.deleteDepartment"),
        summary: t("team.deleteConfirm"),
        visible: rows.length > 0,
        commit: { risk: "R3", destructive: true },
    });

    const filterActive =
        filters.search.trim() !== "" ||
        filters.status !== emptyTeamFilters(advanced).status;
    const emptyView =
        data.error === null && !data.loading && scope.length === 0 && !filterActive;
    const showToolbar = !data.loading && (scope.length > 0 || filterActive);

    const openNew = () => {
        setEditing(null);
        setDrawerOpen(true);
    };

    const openEdit = (row: DepartmentRow) => {
        setEditing(row.department);
        setDrawerOpen(true);
    };

    const closeDrawer = () => {
        setDrawerOpen(false);
        setEditing(null);
    };

    const openAgent = (agent: Agent) => {
        closeDrawer();
        navigate(
            `${base}/agents/${encodeURIComponent(agent.id)}/atendimento`,
        );
    };

    const copy = async (department: Department) => {
        try {
            if (navigator.clipboard?.writeText === undefined) {
                throw new Error("clipboard unavailable");
            }
            await navigator.clipboard.writeText(department.id);
            setNotice({ tone: "success", title: t("team.copiedId") });
        } catch {
            setNotice({ tone: "danger", title: t("team.copyFailed") });
        }
    };

    const archive = async (department: Department) => {
        const next = department.status === "archived" ? "active" : "archived";
        try {
            const saved = await updateStructure(
                "department",
                orgId,
                department.id,
                department.version,
                { status: next },
            );
            data.applyDepartment(saved as Department);
            setNotice({
                tone: "success",
                title:
                    next === "archived"
                        ? t("team.archivedDepartment")
                        : t("team.unarchivedDepartment"),
            });
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("team.actionFailed"),
                body: failureText(failure, t("team.actionFailed")),
            });
        }
    };

    return (
        <main className={emptyView ? "poph-team poph-team--empty" : "poph-team"}>
            <TeamHeader orgName={orgName} total={headerTotal} onNew={openNew} />

            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    className="poph-team-notice"
                    title={notice.title}
                    dismissLabel={t("team.dismiss")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice.body}
                </SofaBanner>
            )}

            {data.error !== null && !data.loading ? (
                <TeamError
                    onRetry={() => void data.reload()}
                    onHome={() => navigate(`${base}/inicio`)}
                />
            ) : data.loading ? (
                <TeamSkeleton />
            ) : (
                <>
                    {scope.length > 0 && (
                        <SofaBanner
                            tone="info"
                            className="poph-team-banner poph-team-banner--info"
                            title={t("team.bannerTitle")}
                            action={
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    onClick={() => navigate(`${base}/agents`)}
                                >
                                    {t("team.bannerAction")}
                                </SofaButton>
                            }
                        >
                            {t("team.bannerBody")}
                        </SofaBanner>
                    )}

                    {data.agentsError && (
                        <SofaBanner
                            tone="warn"
                            className="poph-team-banner"
                            title={t("team.agentsWarningTitle")}
                        >
                            {t("team.agentsWarningBody")}
                        </SofaBanner>
                    )}

                    {showToolbar && (
                        <TeamToolbar
                            filters={filters}
                            advanced={advanced}
                            summary={summary}
                            onChange={(change) =>
                                setFilters((current) => ({ ...current, ...change }))
                            }
                        />
                    )}

                    {scope.length === 0 && !filterActive ? (
                        <TeamEmpty
                            action={
                                <SofaButton
                                    variant="primary"
                                    icon={<IconPlus size={14} aria-hidden="true" />}
                                    onClick={openNew}
                                >
                                    {t("team.emptyAction")}
                                </SofaButton>
                            }
                        />
                    ) : mobile ? (
                        filtered.length === 0 ? (
                            <TeamFilteredEmpty
                                onClear={() => setFilters(emptyTeamFilters(advanced))}
                            />
                        ) : (
                            <TeamCards
                                rows={rows}
                                advanced={advanced}
                                onOpen={openEdit}
                                onCopy={(row) => void copy(row.department)}
                                onArchive={(row) => void archive(row.department)}
                                onDelete={(row) => setToDelete(row.department)}
                            />
                        )
                    ) : (
                        <TeamTable
                            rows={rows}
                            advanced={advanced}
                            footer={footer}
                            onOpen={openEdit}
                            onCopy={(row) => void copy(row.department)}
                            onArchive={(row) => void archive(row.department)}
                            onDelete={(row) => setToDelete(row.department)}
                            onClearFilters={() =>
                                setFilters(emptyTeamFilters(advanced))
                            }
                        />
                    )}
                </>
            )}

            <DepartmentDrawer
                orgId={orgId}
                open={drawerOpen}
                department={editing}
                agents={data.agents}
                advanced={advanced}
                onClose={closeDrawer}
                onOpenAgent={openAgent}
                onSaved={(saved) => {
                    data.applyDepartment(saved);
                    void data.reload(true);
                    setNotice({
                        tone: "success",
                        title:
                            editing === null
                                ? t("team.createdDepartment")
                                : t("team.savedDepartment"),
                    });
                }}
            />

            <DeleteDepartmentDialog
                open={toDelete !== null}
                orgId={orgId}
                department={toDelete}
                agents={data.agents}
                onClose={() => setToDelete(null)}
                onDeleted={() => {
                    const removed = toDelete;
                    setToDelete(null);
                    if (removed !== null) data.removeDepartment(removed.id);
                    void data.reload(true);
                    setNotice({ tone: "success", title: t("team.deletedDepartment") });
                }}
            />
        </main>
    );
}
