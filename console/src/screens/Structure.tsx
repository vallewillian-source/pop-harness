
import { useCallback, useEffect, useId, useState, type ReactNode } from "react";
import { useParams } from "react-router-dom";
import {
    IconBuilding,
    IconGrid,
    IconPlus,
    IconRefresh,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import {
    agentsUsing,
    listAgents,
    listStructure,
    type AgentSummary,
    type Category,
    type Department,
    type StructureRecord,
    type StructureType,
} from "../api/structure";
import { getOrg } from "../api/orgs";
import { DialogDeleteCategory } from "../components/DialogDeleteCategory";
import { DialogDeleteDepartment } from "../components/DialogDeleteDepartment";
import { DialogInviteDepartment } from "../components/DialogInviteDepartment";
import { ModalStructure } from "../components/ModalStructure";
import { useI18n } from "../i18n";
import { useSession } from "../session/Session";
import "../styles/structure.css";

const MANAGER_ROLES = new Set(["manager", "admin", "owner"]);

type State = {
    loading: boolean;
    error: string | null;
    items: StructureRecord[];
};

const STATE_INITIAL: State = { loading: true, error: null, items: [] };

function classStatus(situation: string): string {
    return situation === "active" ? "poph-status--active" : "poph-status--inactive";
}

function labelStatus(
    situation: string,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    switch (situation) {
        case "active":
            return translate("structure.statusActive");
        case "inactive":
            return translate("structure.statusInactive");
        case "archived":
            return translate("structure.statusArchived");
        default:
            return situation;
    }
}

function textAgents(
    total: number | null,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    if (total === null) return translate("structure.agentsCountUnknown");
    return total === 1
        ? translate("structure.agentsCountOne")
        : translate("structure.agentsCountMany", { count: total });
}

type ColumnProps = {
    kind: StructureType;
    org: string;
    agentCount?: (id: string) => number | null;
    onChange?: () => void;
};

function SectionStructure({ kind, org, agentCount, onChange }: ColumnProps) {
    const { translate } = useI18n();
    const { session } = useSession();
    const [state, setState] = useState<State>(STATE_INITIAL);
    const [edit, setEdit] = useState<{ opened: boolean; record: StructureRecord | null }>({
        opened: false,
        record: null,
    });
    const [toDelete, setToDelete] = useState<Department | null>(null);
    const [categoryDelete, setCategoryToDelete] = useState<Category | null>(null);
    const [toInvite, setToInvite] = useState<Department | null>(null);
    const titleId = useId();

    const isDepartment = kind === "department";
    const canInvite =
        isDepartment &&
        (session?.kind === "token" || MANAGER_ROLES.has(session?.role ?? ""));
    const title = isDepartment
        ? translate("structure.departmentsTitle")
        : translate("structure.categoriesTitle");

    const load = useCallback(async () => {
        setState((current) => ({ ...current, loading: true, error: null }));
        try {
            const items = await listStructure(kind, org);
            setState({ loading: false, error: null, items: items });
        } catch (failure) {
            const message =
                failure instanceof Error
                    ? failure.message
                    : isDepartment
                      ? translate("structure.loadDepartmentsError")
                      : translate("structure.loadCategoriesError");
            setState({ loading: false, error: message, items: [] });
        }
    }, [kind, org, isDepartment, translate]);

    useEffect(() => {
        void load();
    }, [load]);

    function onSaveRecord(record: StructureRecord) {
        setState((current) => {
            const exists = current.items.some((item) => item.id === record.id);
            const items = exists
                ? current.items.map((item) => (item.id === record.id ? record : item))
                : [...current.items, record];
            return { ...current, items: items };
        });
        onChange?.();
        void load();
    }

    const buttonNew = (
        <SofaButton
            variant="primary"
            icon={<IconPlus aria-hidden="true" />}
            onClick={() => setEdit({ opened: true, record: null })}
        >
            {isDepartment
                ? translate("structure.modalTitleNewDepartment")
                : translate("structure.modalTitleNewCategory")}
        </SofaButton>
    );

    let content: ReactNode;
    if (state.loading && state.items.length === 0) {
        content = (
            <div
                aria-busy="true"
                aria-label={
                    isDepartment
                        ? translate("structure.loadingDepartments")
                        : translate("structure.loadingCategories")
                }
            >
                <SofaSkeleton lines={3} />
            </div>
        );
    } else if (state.error) {
        content = (
            <SofaErrorState
                title={
                    isDepartment
                        ? translate("structure.errorDepartmentsTitle")
                        : translate("structure.errorCategoriesTitle")
                }
                description={translate("structure.errorDescription")}
                details={state.error}
                retry={{ label: translate("structure.retry"), onClick: () => void load() }}
            />
        );
    } else if (state.items.length === 0) {
        content = (
            <SofaEmptyState
                icon={isDepartment ? <IconBuilding aria-hidden="true" /> : <IconGrid aria-hidden="true" />}
                title={
                    isDepartment
                        ? translate("structure.emptyDepartmentsTitle")
                        : translate("structure.emptyCategoriesTitle")
                }
                description={
                    isDepartment
                        ? translate("structure.emptyDepartmentsDescription")
                        : translate("structure.emptyCategoriesDescription")
                }
                action={
                    <SofaButton
                        variant="primary"
                        icon={<IconPlus aria-hidden="true" />}
                        onClick={() => setEdit({ opened: true, record: null })}
                    >
                        {isDepartment
                            ? translate("structure.createFirstDepartment")
                            : translate("structure.createFirstCategory")}
                    </SofaButton>
                }
            />
        );
    } else {
        content = (
            <ul
                className="poph-structure__list"
                aria-label={
                    isDepartment
                        ? translate("structure.listDepartmentsAria")
                        : translate("structure.listCategoriesAria")
                }
            >
                {state.items.map((item) => (
                    <li className="poph-structure__line" key={item.id}>
                        <div className="poph-structure__text">
                            <span className="poph-structure__name">{item.name}</span>
                            <span className="poph-structure__description">
                                {item.description || translate("structure.noDescription")}
                            </span>
                            {isDepartment && agentCount && (
                                <span className="poph-mono-muted">
                                    {textAgents(agentCount(item.id), translate)}
                                </span>
                            )}
                        </div>
                        <div className="poph-structure__actions">
                            <span className={`poph-status ${classStatus(item.status)}`}>
                                <span className="poph-status__point" aria-hidden="true" />
                                {labelStatus(item.status, translate)}
                            </span>
                            {canInvite && (
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    aria-label={translate("structure.inviteDepartmentAria", {
                                        name: item.name,
                                    })}
                                    onClick={() => setToInvite(item as Department)}
                                >
                                    {translate("structure.invite")}
                                </SofaButton>
                            )}
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                aria-label={
                                    isDepartment
                                        ? translate("structure.editDepartmentAria", { name: item.name })
                                        : translate("structure.editCategoryAria", { name: item.name })
                                }
                                onClick={() => setEdit({ opened: true, record: item })}
                            >
                                {translate("structure.edit")}
                            </SofaButton>
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                aria-label={
                                    isDepartment
                                        ? translate("structure.deleteDepartmentAria", { name: item.name })
                                        : translate("structure.deleteCategoryAria", { name: item.name })
                                }
                                onClick={() =>
                                    isDepartment
                                        ? setToDelete(item as Department)
                                        : setCategoryToDelete(item as Category)
                                }
                            >
                                {translate("structure.delete")}
                            </SofaButton>
                        </div>
                    </li>
                ))}
            </ul>
        );
    }

    return (
        <section className="poph-section poph-structure__section" aria-labelledby={titleId}>
            <div className="poph-structure__header">
                <div className="poph-structure__title-block">
                    <h2 id={titleId} className="poph-section__title">
                        {title}
                    </h2>
                    <p className="poph-structure__help">
                        {isDepartment
                            ? translate("structure.departmentsHelp")
                            : translate("structure.categoriesHelp")}
                    </p>
                </div>
                <div className="poph-structure__actions-section">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh aria-hidden="true" />}
                        onClick={() => void load()}
                        loading={state.loading && state.items.length > 0}
                    >
                        {translate("structure.refresh")}
                    </SofaButton>
                    {buttonNew}
                </div>
            </div>

            {content}

            <ModalStructure
                kind={kind}
                org={org}
                opened={edit.opened}
                registration={edit.record}
                onClose={() => setEdit({ opened: false, record: null })}
                onSave={onSaveRecord}
            />

            {isDepartment && (
                <DialogDeleteDepartment
                    opened={toDelete !== null}
                    onClose={() => setToDelete(null)}
                    org={org}
                    department={toDelete}
                    onDelete={() => {
                        setToDelete(null);
                        onChange?.();
                        void load();
                    }}
                />
            )}

            {isDepartment && (
                <DialogInviteDepartment
                    opened={toInvite !== null}
                    onClose={() => setToInvite(null)}
                    org={org}
                    department={toInvite}
                />
            )}

            {!isDepartment && (
                <DialogDeleteCategory
                    opened={categoryDelete !== null}
                    onClose={() => setCategoryToDelete(null)}
                    org={org}
                    category={categoryDelete}
                    onDelete={() => {
                        setCategoryToDelete(null);
                        onChange?.();
                        void load();
                    }}
                />
            )}
        </section>
    );
}

export function Structure() {
    const { translate } = useI18n();
    const { orgId = "" } = useParams();
    const [nameOrg, setOrgName] = useState<string | null>(null);
    const [agents, setAgents] = useState<AgentSummary[] | null>(null);

    const loadAgents = useCallback(async () => {
        try {
            setAgents(await listAgents(orgId));
        } catch {
            setAgents(null);
        }
    }, [orgId]);

    useEffect(() => {
        setOrgName(null);
        getOrg(orgId)
            .then((org) => setOrgName(org.name))
            .catch(() => setOrgName(null));
        void loadAgents();
    }, [orgId, loadAgents]);

    const count = (id: string): number | null =>
        agents === null ? null : agentsUsing(agents, id).length;

    return (
        <div className="poph-page poph-structure">
            <div className="poph-page__top">
                <div>
                    <p className="poph-structure__eyebrow">
                        {nameOrg
                            ? translate("structure.eyebrowOrg", { name: nameOrg })
                            : translate("structure.eyebrow")}
                    </p>
                    <h1 className="poph-page__title">{translate("structure.pageTitle")}</h1>
                    <p className="poph-page__description">
                        {translate("structure.pageDescription")}
                    </p>
                </div>
                <div className="poph-page__actions">
                    <SofaButton
                        variant="secondary"
                        icon={<IconRefresh aria-hidden="true" />}
                        onClick={() => void loadAgents()}
                    >
                        {translate("structure.refreshAgents")}
                    </SofaButton>
                </div>
            </div>

            <SectionStructure
                kind="department"
                org={orgId}
                agentCount={count}
                onChange={() => void loadAgents()}
            />
            <SectionStructure kind="category" org={orgId} />
        </div>
    );
}
