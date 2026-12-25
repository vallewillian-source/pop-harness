import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Navigate, useNavigate } from "react-router-dom";
import {
    IconBuilding,
    IconCopy,
    IconDownload,
    IconMoreHorizontal,
    IconPencil,
    IconPlus,
    IconRefresh,
    IconTrash,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaEmptyState,
    SofaErrorState,
    SofaFilterSelect,
    SofaIconButton,
    SofaMenu,
    SofaSearchField,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaCountChip,
} from "@sofacoding/sofa-ui";
import type { OrgInList } from "../../api/client";
import { deleteOrg, listOrgs, retentionDays } from "../../api/orgs";
import { downloadFile, exportOrg } from "../../api/backup";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../../components/shell/mode";
import { useSession } from "../../session/Session";
import { OrgDrawer } from "../../components/companies/OrgDrawer";
import { DialogExclusion } from "../../components/DialogExclusion";
import { ConnectModelCard } from "../../components/setup/ConnectModelCard";
import { FirstRunChoices } from "../../components/setup/FirstRunChoices";
import { useInstanceModel } from "../../components/setup/useInstanceModel";
import { modelConfigured } from "../../api/instanceModel";
import "../../styles/companies.css";

type StatusFilter = "all" | "active" | "inactive" | "archived";

type Filters = {
    search: string;
    status: StatusFilter;
};

type Notice = { tone: "success" | "danger" | "warn"; title: string; body?: string };

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLocaleLowerCase();
}

const STATUS_ORDER: Record<string, number> = { active: 0, inactive: 1, archived: 2 };

function visible(items: OrgInList[], filters: Filters): OrgInList[] {
    const search = normalize(filters.search.trim());
    return [...items]
        .filter((org) => filters.status === "all" || org.status === filters.status)
        .filter((org) => {
            if (search === "") return true;
            return normalize(`${org.name} ${org.slug}`).includes(search);
        })
        .sort((left, right) => {
            const rank =
                (STATUS_ORDER[left.status] ?? 3) - (STATUS_ORDER[right.status] ?? 3);
            if (rank !== 0) return rank;
            return left.name.localeCompare(right.name);
        });
}

function statusLabel(
    status: string,
): "companies.statusActiveOne" | "companies.statusInactiveOne" | "companies.statusArchivedOne" {
    if (status === "inactive") return "companies.statusInactiveOne";
    if (status === "archived") return "companies.statusArchivedOne";
    return "companies.statusActiveOne";
}

function statusTone(status: string): "success" | "muted" {
    return status === "active" ? "success" : "muted";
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

export function CompaniesScreen() {
    const navigate = useNavigate();
    const { translate: t, formatDate } = useI18n();
    const { advanced } = useConsoleMode();
    const { session, reloadOrgs } = useSession();
    const mobile = useIsMobile();

    const [items, setItems] = useState<OrgInList[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [filters, setFilters] = useState<Filters>({ search: "", status: "all" });
    const [notice, setNotice] = useState<Notice | null>(null);
    const [drawerOpen, setDrawerOpen] = useState(false);
    const [editing, setEditing] = useState<OrgInList | null>(null);
    const [deleting, setDeleting] = useState<OrgInList | null>(null);
    const scratchTrigger = useRef<HTMLButtonElement | null>(null);

    const firstRunCandidate =
        session?.scope === "global" &&
        !loading &&
        error === null &&
        items !== null &&
        items.length === 0;
    const instanceModel = useInstanceModel(firstRunCandidate);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            setItems(await listOrgs());
        } catch (failure) {
            setItems(null);
            setError(
                failure instanceof Error && failure.message !== ""
                    ? failure.message
                    : t("companies.loadErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [t]);

    useEffect(() => {
        void load();
    }, [load]);

    useEffect(() => {
        setNotice(null);
    }, [filters]);

    const filtered = useMemo(
        () => (items === null ? [] : visible(items, filters)),
        [items, filters],
    );
    const total = useMemo(() => {
        if (items === null) return 0;
        return filters.status === "all"
            ? items.length
            : items.filter((org) => org.status === filters.status).length;
    }, [items, filters.status]);

    const summary = t(
        filters.status === "active" ? "companies.summaryActive" : "companies.summary",
        { shown: filtered.length, total },
    );

    const open = (org: OrgInList) => navigate(`/orgs/${encodeURIComponent(org.id)}/inicio`);

    const copy = async (org: OrgInList) => {
        try {
            if (navigator.clipboard?.writeText === undefined) throw new Error("clipboard");
            await navigator.clipboard.writeText(org.id);
            setNotice({ tone: "success", title: t("companies.copiedId") });
        } catch {
            setNotice({ tone: "danger", title: t("companies.copyFailed") });
        }
    };

    const exportOne = async (org: OrgInList) => {
        try {
            const file = await exportOrg(org.id, false);
            downloadFile(file);
            setNotice({
                tone: "success",
                title: t("companies.exported", { name: org.name }),
            });
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("companies.exportFailed"),
                body: failure instanceof Error ? failure.message : undefined,
            });
        }
    };

    if (session !== null && session.scope !== "global" && session.orgs[0] !== undefined) {
        return (
            <Navigate
                to={`/orgs/${encodeURIComponent(session.orgs[0].id)}/inicio`}
                replace
            />
        );
    }

    const filterActive =
        filters.search.trim() !== "" || filters.status !== "all";
    const empty = !loading && error === null && (items?.length ?? 0) === 0;

    const openNew = () => {
        setEditing(null);
        setDrawerOpen(true);
    };

    const openEdit = (org: OrgInList) => {
        setEditing(org);
        setDrawerOpen(true);
    };

    const closeDrawer = () => {
        setDrawerOpen(false);
        setEditing(null);
        const trigger = scratchTrigger.current;
        if (trigger !== null) {
            window.requestAnimationFrame(() => trigger.focus({ preventScroll: true }));
        }
    };

    const drawer = (
        <OrgDrawer
            open={drawerOpen}
            org={editing}
            advanced={advanced}
            onClose={closeDrawer}
            onCreated={(created) => {
                setDrawerOpen(false);
                setEditing(null);
                setNotice({ tone: "success", title: t("companies.created") });
                void load();
                void reloadOrgs();
                navigate(`/orgs/${encodeURIComponent(created.id)}/inicio`);
            }}
            onSaved={(saved) => {
                setItems((current) =>
                    current === null
                        ? current
                        : current.map((item) =>
                              item.id === saved.id ? { ...item, ...saved } : item,
                          ),
                );
                setNotice({ tone: "success", title: t("companies.saved") });
                void reloadOrgs();
            }}
        />
    );

    if (firstRunCandidate && instanceModel.status !== "unavailable") {
        return (
            <main className="poph-cos poph-cos--empty">
                <div className="poph-setup-page">
                    <header className="poph-setup-page__head">
                        <h1 className="poph-setup-page__title">{t("setup.pageTitle")}</h1>
                    </header>
                    {instanceModel.status === "loading" ? (
                        <div className="poph-setup-page__loading" aria-busy="true">
                            <SofaSkeleton lines={6} />
                        </div>
                    ) : instanceModel.status === "ready" &&
                      instanceModel.model !== null &&
                      !modelConfigured(instanceModel.model) ? (
                        <ConnectModelCard
                            model={instanceModel.model}
                            onApplied={instanceModel.setModel}
                        />
                    ) : instanceModel.status === "ready" && instanceModel.model !== null ? (
                        <FirstRunChoices
                            onStartFromScratch={(trigger) => {
                                scratchTrigger.current = trigger ?? null;
                                openNew();
                            }}
                            onExampleCreated={() => reloadOrgs()}
                        />
                    ) : null}
                </div>
                {drawer}
            </main>
        );
    }

    return (
        <main className={empty ? "poph-cos poph-cos--empty" : "poph-cos"}>
            <header className="poph-cos-head">
                <div className="poph-cos-head__texts">
                    <p className="poph-cos-head__eyebrow">{t("companies.eyebrow")}</p>
                    <div className="poph-cos-head__titleline">
                        <h1 className="poph-cos-head__title">{t("companies.pageTitle")}</h1>
                        {(items?.length ?? 0) > 0 && (
                            <SofaCountChip className="poph-cos-head__count">
                                {items?.length}
                            </SofaCountChip>
                        )}
                    </div>
                    <p className="poph-cos-head__description">
                        {t("companies.description")}
                    </p>
                </div>
                <SofaButton
                    variant="primary"
                    className="poph-cos-head__new"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                    onClick={openNew}
                >
                    {t("companies.newCompany")}
                </SofaButton>
            </header>

            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    className="poph-cos-notice"
                    title={notice.title}
                    dismissLabel={t("companies.dismiss")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice.body}
                </SofaBanner>
            )}

            {error !== null && items === null ? (
                <SofaCard className="poph-cos-state">
                    <SofaErrorState
                        title={t("companies.loadErrorTitle")}
                        description={error}
                        retry={{
                            label: t("companies.retry"),
                            onClick: () => void load(),
                        }}
                    />
                </SofaCard>
            ) : loading && items === null ? (
                <div className="poph-cos-loading" aria-busy="true" aria-label={t("companies.loading")}>
                    <SofaSkeleton height={36} radius="10px" />
                    <SofaSkeleton lines={5} />
                </div>
            ) : empty && !filterActive ? (
                <SofaCard className="poph-cos-state">
                    <SofaEmptyState
                        icon={<IconBuilding size={22} aria-hidden="true" />}
                        title={t("companies.emptyTitle")}
                        description={t("companies.emptyBody")}
                        action={
                            <SofaButton variant="primary" onClick={openNew}>
                                {t("companies.emptyAction")}
                            </SofaButton>
                        }
                    />
                </SofaCard>
            ) : (
                <>
                    <div className="poph-cos-toolbar">
                        <div className="poph-cos-toolbar__left">
                            <SofaSearchField
                                label={t("companies.searchLabel")}
                                value={filters.search}
                                onValueChange={(search) =>
                                    setFilters((current) => ({ ...current, search }))
                                }
                                placeholder={t("companies.searchPlaceholder")}
                                clearLabel={t("companies.clearSearch")}
                                size="md"
                                className="poph-cos-toolbar__search"
                            />
                            <SofaFilterSelect
                                label={t("companies.statusFilter")}
                                value={filters.status}
                                onChange={(status) =>
                                    setFilters((current) => ({
                                        ...current,
                                        status: status as StatusFilter,
                                    }))
                                }
                                options={[
                                    { value: "all", label: t("companies.statusAll") },
                                    { value: "active", label: t("companies.statusActive") },
                                    { value: "inactive", label: t("companies.statusInactive") },
                                    { value: "archived", label: t("companies.statusArchived") },
                                ]}
                            />
                        </div>
                        <div className="poph-cos-toolbar__right">
                            <span className="poph-cos-toolbar__summary">{summary}</span>
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                icon={<IconRefresh size={14} aria-hidden="true" />}
                                loading={loading}
                                onClick={() => void load()}
                            >
                                {t("companies.refresh")}
                            </SofaButton>
                        </div>
                    </div>

                    {filtered.length === 0 ? (
                        <SofaCard className="poph-cos-state">
                            <SofaEmptyState
                                icon={<IconBuilding size={22} aria-hidden="true" />}
                                title={t("companies.filteredTitle")}
                                description={t("companies.filteredBody")}
                                action={
                                    <SofaButton
                                        variant="secondary"
                                        onClick={() =>
                                            setFilters({ search: "", status: "all" })
                                        }
                                    >
                                        {t("companies.clearFilters")}
                                    </SofaButton>
                                }
                            />
                        </SofaCard>
                    ) : mobile ? (
                        <div className="poph-cos-cards">
                            {filtered.map((org) => (
                                <article
                                    key={org.id}
                                    className="poph-cos-card"
                                    onClick={() => open(org)}
                                >
                                    <div className="poph-cos-card__top">
                                        <span className="poph-cos-icon" aria-hidden="true">
                                            <IconBuilding size={16} />
                                        </span>
                                        <div className="poph-cos-card__texts">
                                            <h2 className="poph-cos-card__title">{org.name}</h2>
                                            <span className="poph-cos-mono">{org.slug}</span>
                                        </div>
                                        <SofaStatusIndicator tone={statusTone(org.status)}>
                                            {t(statusLabel(org.status))}
                                        </SofaStatusIndicator>
                                    </div>
                                    <div className="poph-cos-card__meta">
                                        <span>
                                            {t("companies.columnAgents")}:{" "}
                                            {agentsText(org, t)}
                                        </span>
                                        <span>
                                            {t("companies.columnRetention")}:{" "}
                                            {retentionText(org, t)}
                                        </span>
                                        <span>
                                            {t("companies.columnUpdated")}:{" "}
                                            {formatDate(org.updated_at)}
                                        </span>
                                    </div>
                                    <div
                                        className="poph-cos-card__foot"
                                        onClick={(event) => event.stopPropagation()}
                                    >
                                        <SofaButton
                                            variant="secondary"
                                            size="sm"
                                            onClick={() => open(org)}
                                        >
                                            {t("companies.open")}
                                        </SofaButton>
                                        <SofaMenu
                                            align="end"
                                            label={t("companies.rowActions", { name: org.name })}
                                            items={[
                                                {
                                                    id: "edit",
                                                    label: t("companies.edit"),
                                                    icon: (
                                                        <IconPencil
                                                            size={15}
                                                            aria-hidden="true"
                                                        />
                                                    ),
                                                    onSelect: () => openEdit(org),
                                                },
                                                {
                                                    id: "export",
                                                    label: t("companies.export"),
                                                    icon: (
                                                        <IconDownload
                                                            size={15}
                                                            aria-hidden="true"
                                                        />
                                                    ),
                                                    onSelect: () => void exportOne(org),
                                                },
                                                ...(advanced
                                                    ? [
                                                          {
                                                              id: "copy",
                                                              label: t("companies.copyId"),
                                                              icon: (
                                                                  <IconCopy
                                                                      size={15}
                                                                      aria-hidden="true"
                                                                  />
                                                              ),
                                                              onSelect: () => void copy(org),
                                                          },
                                                      ]
                                                    : []),
                                                {
                                                    id: "delete",
                                                    label: t("companies.delete"),
                                                    icon: (
                                                        <IconTrash
                                                            size={15}
                                                            aria-hidden="true"
                                                        />
                                                    ),
                                                    danger: true,
                                                    onSelect: () => setDeleting(org),
                                                },
                                            ]}
                                            trigger={
                                                <SofaIconButton
                                                    label={t("companies.rowActions", {
                                                        name: org.name,
                                                    })}
                                                    size={32}
                                                >
                                                    <IconMoreHorizontal
                                                        size={16}
                                                        aria-hidden="true"
                                                    />
                                                </SofaIconButton>
                                            }
                                        />
                                    </div>
                                </article>
                            ))}
                        </div>
                    ) : (
                        <div className="poph-cos-table-wrap">
                            <table className="poph-cos-table" aria-label={t("companies.tableLabel")}>
                                <thead>
                                    <tr>
                                        <th scope="col">{t("companies.columnCompany")}</th>
                                        <th scope="col">{t("companies.columnStatus")}</th>
                                        <th scope="col">{t("companies.columnAgents")}</th>
                                        <th scope="col">{t("companies.columnRetention")}</th>
                                        <th scope="col">{t("companies.columnUpdated")}</th>
                                        <th scope="col" className="poph-cos-table__actions-head">
                                            {t("companies.columnActions")}
                                        </th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {filtered.map((org) => (
                                        <tr key={org.id} onClick={() => open(org)}>
                                            <td>
                                                <div className="poph-cos-cell">
                                                    <span className="poph-cos-icon" aria-hidden="true">
                                                        <IconBuilding size={16} />
                                                    </span>
                                                    <span className="poph-cos-cell__texts">
                                                        <span className="poph-cos-cell__name">
                                                            {org.name}
                                                        </span>
                                                        <span className="poph-cos-mono">
                                                            {org.slug}
                                                        </span>
                                                    </span>
                                                </div>
                                            </td>
                                            <td>
                                                <SofaStatusIndicator tone={statusTone(org.status)}>
                                                    {t(statusLabel(org.status))}
                                                </SofaStatusIndicator>
                                            </td>
                                            <td>
                                                <span className="poph-cos-text">
                                                    {agentsText(org, t)}
                                                </span>
                                            </td>
                                            <td>
                                                <span className="poph-cos-text">
                                                    {retentionText(org, t)}
                                                </span>
                                            </td>
                                            <td>
                                                <span className="poph-cos-text">
                                                    {formatDate(org.updated_at)}
                                                </span>
                                            </td>
                                            <td
                                                className="poph-cos-table__actions"
                                                onClick={(event) => event.stopPropagation()}
                                            >
                                                <SofaButton
                                                    variant="secondary"
                                                    size="sm"
                                                    onClick={() => open(org)}
                                                >
                                                    {t("companies.open")}
                                                </SofaButton>
                                                <SofaMenu
                                                    align="end"
                                                    label={t("companies.rowActions", {
                                                        name: org.name,
                                                    })}
                                                    items={[
                                                        {
                                                            id: "edit",
                                                            label: t("companies.edit"),
                                                            icon: (
                                                                <IconPencil
                                                                    size={15}
                                                                    aria-hidden="true"
                                                                />
                                                            ),
                                                            onSelect: () => openEdit(org),
                                                        },
                                                        {
                                                            id: "export",
                                                            label: t("companies.export"),
                                                            icon: (
                                                                <IconDownload
                                                                    size={15}
                                                                    aria-hidden="true"
                                                                />
                                                            ),
                                                            onSelect: () => void exportOne(org),
                                                        },
                                                        ...(advanced
                                                            ? [
                                                                  {
                                                                      id: "copy",
                                                                      label: t("companies.copyId"),
                                                                      icon: (
                                                                          <IconCopy
                                                                              size={15}
                                                                              aria-hidden="true"
                                                                          />
                                                                      ),
                                                                      onSelect: () => void copy(org),
                                                                  },
                                                              ]
                                                            : []),
                                                        {
                                                            id: "delete",
                                                            label: t("companies.delete"),
                                                            icon: (
                                                                <IconTrash
                                                                    size={15}
                                                                    aria-hidden="true"
                                                                />
                                                            ),
                                                            danger: true,
                                                            onSelect: () => setDeleting(org),
                                                        },
                                                    ]}
                                                    trigger={
                                                        <SofaIconButton
                                                            label={t("companies.rowActions", {
                                                                name: org.name,
                                                            })}
                                                            size={32}
                                                        >
                                                            <IconMoreHorizontal
                                                                size={16}
                                                                aria-hidden="true"
                                                            />
                                                        </SofaIconButton>
                                                    }
                                                />
                                            </td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    )}
                </>
            )}

            {drawer}

            <DialogExclusion
                opened={deleting !== null}
                onClose={() => setDeleting(null)}
                title={t("companies.deleteTitle")}
                description={t("companies.deleteDescription", {
                    name: deleting?.name ?? "",
                })}
                resource={deleting?.name ?? ""}
                labelResource={t("companies.deleteResource")}
                labelConfirm={t("companies.deleteConfirm")}
                consequencia={
                    <p className="poph-cos-impact">{t("companies.deleteConsequence")}</p>
                }
                allowForce
                forceOnlyAfterRefusal
                labelForce={t("companies.deleteForce")}
                descriptionForce={t("companies.deleteForceHint")}
                onConfirm={async (force) => {
                    if (deleting !== null) await deleteOrg(deleting.id, force);
                }}
                onDelete={() => {
                    const removed = deleting;
                    setDeleting(null);
                    if (removed !== null) {
                        setItems((current) =>
                            current === null
                                ? current
                                : current.filter((item) => item.id !== removed.id),
                        );
                    }
                    void reloadOrgs();
                }}
            />
        </main>
    );
}

function agentsText(
    org: OrgInList,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    const count = org.agents_active_count ?? 0;
    if (count === 0) return translate("companies.noAgents");
    if (count === 1) return translate("companies.agentsOne");
    return translate("companies.agentsMany", { count });
}

function retentionText(
    org: OrgInList,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    const days = retentionDays(org);
    if (days === undefined) return translate("companies.retentionDefault");
    if (days === 0) return translate("companies.retentionNever");
    return translate("companies.retentionDays", { days });
}
