import { useEffect, useMemo, useState, type FormEvent } from "react";
import {
    IconCopy,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSwitch,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Agent } from "../../api/agents";
import { useAffordance } from "../../assistant";
import {
    createStructure,
    getStructure,
    updateStructure,
    type Department,
} from "../../api/structure";
import { useI18n } from "../../i18n";
import {
    ExtensionTeamDepartmentProvider,
    ExtensionTeamSlots,
} from "../../extensions/registry";
import { departmentAgents, departmentRoles } from "./teamData";

const NAME_LIMIT = 120;

type Errors = {
    name?: string;
};

const FIELDS_API: Record<string, keyof Errors> = {
    name: "name",
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type DepartmentDrawerProps = {
    orgId: string;
    open: boolean;
    department: Department | null;
    agents: Agent[] | null;
    advanced: boolean;
    onClose: () => void;
    onSaved: (department: Department) => void;
    onOpenAgent: (agent: Agent) => void;
};

export function DepartmentDrawer({
    orgId,
    open,
    department,
    agents,
    advanced,
    onClose,
    onSaved,
    onOpenAgent,
}: DepartmentDrawerProps) {
    const { translate: t, formatDateTime } = useI18n();
    const [current, setCurrent] = useState<Department | null>(null);
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [active, setActive] = useState(true);
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [copied, setCopied] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!open) return;
        setCurrent(department);
        setName(department?.name ?? "");
        setDescription(department?.description ?? "");
        setActive(department === null || department.status === "active");
        setVersion(department?.version ?? 0);
        setErrors({});
        setGeneral(null);
        setConflict(null);
        setCopied(false);
        setBusy(false);
    }, [open, department]);

    useEffect(() => {
        if (!copied) return;
        const timer = window.setTimeout(() => setCopied(false), 2000);
        return () => window.clearTimeout(timer);
    }, [copied]);

    const editing = current !== null;

    const users = useMemo(() => {
        if (current === null || agents === null) return [];
        return departmentAgents(agents, current.id);
    }, [current, agents]);

    const teamDepartment = useMemo(
        () =>
            current === null
                ? null
                : { orgId, department: { id: current.id, name: current.name } },
        [current, orgId],
    );

    function validate(): boolean {
        const found: Errors = {};
        if (name.trim() === "") {
            found.name = t("team.nameRequired");
        } else if (name.trim().length > NAME_LIMIT) {
            found.name = t("team.nameTooLong", { limit: NAME_LIMIT });
        }
        setErrors(found);
        return Object.keys(found).length === 0;
    }

    async function reload() {
        if (current === null) return;
        try {
            const fresh = await getStructure("department", orgId, current.id);
            setCurrent(fresh as Department);
            setVersion(fresh.version);
            setConflict(null);
        } catch {
            setConflict(t("team.conflictBody"));
        }
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        if (busy) return;
        if (!validate()) return;
        setGeneral(null);
        setConflict(null);
        setBusy(true);

        try {
            if (current === null) {
                const created = await createStructure("department", orgId, {
                    name: name.trim(),
                    description: description.trim(),
                });
                onSaved(created as Department);
                onClose();
                return;
            }
            const saved = await updateStructure(
                "department",
                orgId,
                current.id,
                version,
                {
                    name: name.trim(),
                    description: description.trim(),
                    status: active ? "active" : "inactive",
                },
            );
            onSaved(saved as Department);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const fresh = await getStructure(
                    "department",
                    orgId,
                    current?.id ?? "",
                ).catch(() => null);
                if (fresh !== null) {
                    setVersion(fresh.version);
                    setConflict(`${t("team.conflictBody")} v${fresh.version}.`);
                } else {
                    setConflict(t("team.conflictBody"));
                }
                return;
            }
            if (failure instanceof ApiError) {
                const details = failure.details as
                    | Record<string, unknown>
                    | null
                    | undefined;
                const field =
                    typeof details?.["field"] === "string"
                        ? details["field"]
                        : undefined;
                const reason =
                    typeof details?.["reason"] === "string"
                        ? details["reason"]
                        : failure.message;
                const target = field === undefined ? undefined : FIELDS_API[field];
                if (target !== undefined) {
                    setErrors({ [target]: reason });
                    return;
                }
                setGeneral(failure.message);
                return;
            }
            setGeneral(t("team.unexpectedSaveError"));
        } finally {
            setBusy(false);
        }
    }

    const copyId = async () => {
        if (current === null) return;
        try {
            if (navigator.clipboard?.writeText === undefined) {
                throw new Error("clipboard unavailable");
            }
            await navigator.clipboard.writeText(current.id);
            setCopied(true);
        } catch {
            setGeneral(t("team.copyFailed"));
        }
    };

    const dirty =
        current === null
            ? name.trim() !== "" || description.trim() !== ""
            : name !== current.name ||
              description !== current.description ||
              active !== (current.status === "active");

    useAffordance({
        id: "team.department_name",
        kind: "text",
        label: t("team.fieldName"),
        value: name,
        visible: open,
        enabled: !busy,
        onChange: (value) => setName(String(value)),
    });

    useAffordance({
        id: "team.department_description",
        kind: "text",
        label: t("team.fieldDescription"),
        value: description,
        visible: open,
        enabled: !busy,
        onChange: (value) => setDescription(String(value)),
    });

    useAffordance({
        id: "team.department_active",
        kind: "toggle",
        label: t("team.activeLabel"),
        value: active,
        visible: open && editing,
        enabled: !busy,
        onChange: (value) => setActive(value === true || value === "true"),
    });

    useAffordance({
        id: "team.copy_id",
        kind: "button",
        label: t("team.copyId"),
        visible: open && advanced && editing,
        enabled: !busy,
        onClick: () => void copyId(),
    });

    useAffordance({
        id: "team.create",
        kind: "commit",
        label: t("team.create"),
        summary: t("team.createdDepartment"),
        visible: open && !editing,
        enabled: !busy && name.trim() !== "",
        dirty,
        commit: { risk: "R1", destructive: false },
    });

    useAffordance({
        id: "team.save",
        kind: "commit",
        label: t("team.save"),
        summary: t("team.savedDepartment"),
        visible: open && editing,
        enabled: !busy && dirty,
        dirty,
        commit: { risk: "R1", destructive: false },
    });

    const title = editing ? t("team.drawerEditTitle") : t("team.drawerNewTitle");

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={title}
            description={
                editing
                    ? advanced
                        ? t("team.drawerAdvancedDescription", {
                              name: current?.name ?? "",
                          })
                        : t("team.drawerEditDescription", {
                              name: current?.name ?? "",
                          })
                    : t("team.drawerNewDescription")
            }
            closeLabel={t("team.drawerClose")}
            size="lg"
            className="poph-team-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("team.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={busy}
                        onClick={() => void save()}
                    >
                        {editing ? t("team.save") : t("team.create")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-team-form" onSubmit={(event) => void save(event)} noValidate>
                {conflict !== null && (
                    <SofaBanner
                        tone="warn"
                        title={t("team.conflictTitle")}
                        action={
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => void reload()}
                            >
                                {t("team.reload")}
                            </SofaButton>
                        }
                    >
                        {conflict}
                    </SofaBanner>
                )}
                {general !== null && (
                    <SofaBanner tone="danger" title={t("team.saveFailed")}>
                        {general}
                    </SofaBanner>
                )}

                <section className="poph-team-form__section">
                    <h3 className="poph-team-form__title">{t("team.sectionBasics")}</h3>
                    <SofaField
                        label={t("team.fieldName")}
                        hint={t("team.fieldNameHint")}
                        error={errors.name}
                        required
                        htmlFor="poph-team-nome"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={name}
                                autoComplete="off"
                                autoFocus
                                onChange={(event) => setName(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={t("team.fieldDescription")}
                        hint={t("team.fieldDescriptionHint")}
                        htmlFor="poph-team-descricao"
                    >
                        {(control) => (
                            <SofaTextarea
                                {...withoutDescribedBy(control)}
                                rows={3}
                                value={description}
                                onChange={(event) =>
                                    setDescription(event.target.value)
                                }
                            />
                        )}
                    </SofaField>
                </section>

                {!editing && (
                    <SofaCard className="poph-team-usage">
                        <p className="poph-team-form__title">{t("team.sectionUsage")}</p>
                        <ul>
                            <li>{t("team.usageDefault")}</li>
                            <li>{t("team.usageHandoff")}</li>
                        </ul>
                        <p className="poph-team-usage__note">
                            {t("team.usageNotUser")}
                        </p>
                    </SofaCard>
                )}

                {editing && (
                    <SofaSwitch
                        label={t("team.activeLabel")}
                        description={t("team.activeHint")}
                        checked={active}
                        onChange={(event) => setActive(event.target.checked)}
                    />
                )}

                {editing && (
                    <SofaCard className="poph-team-agents">
                        <p className="poph-team-agents__title">
                            {t("team.sectionAgents")}
                        </p>
                        <p className="poph-team-agents__hint">
                            {t("team.agentsHint")}
                        </p>
                        {users.length === 0 ? (
                            <p className="poph-team-agents__empty">
                                {agents === null
                                    ? t("team.agentsWarningBody")
                                    : t("team.agentsEmpty")}
                            </p>
                        ) : (
                            <ul className="poph-team-agents__list">
                                {users.map((agent) => {
                                    const roles = departmentRoles(
                                        agent,
                                        current?.id ?? "",
                                    );
                                    const role =
                                        roles.isDefault && roles.isHandoff
                                            ? t("team.agentRoleBoth")
                                            : roles.isHandoff
                                              ? t("team.agentRoleHandoff")
                                              : t("team.agentRoleDefault");
                                    return (
                                        <li key={agent.id}>
                                            <span className="poph-team-agents__texts">
                                                <span className="poph-team-agents__name">
                                                    {agent.name}
                                                </span>
                                                <span className="poph-team-agents__role">
                                                    {role}
                                                </span>
                                            </span>
                                            <SofaButton
                                                variant="subtle"
                                                size="sm"
                                                onClick={() => onOpenAgent(agent)}
                                            >
                                                {t("team.openAgentService")}
                                            </SofaButton>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                    </SofaCard>
                )}

                {editing && (
                    <ExtensionTeamDepartmentProvider value={teamDepartment}>
                        <ExtensionTeamSlots />
                    </ExtensionTeamDepartmentProvider>
                )}

                {advanced && editing && current !== null && (
                    <section className="poph-team-form__section">
                        <h3 className="poph-team-form__title">
                            {t("team.sectionTechnical")}
                        </h3>
                        <dl className="poph-team-form__ids">
                            <div>
                                <dt>{t("team.fieldId")}</dt>
                                <dd>{current.id}</dd>
                            </div>
                            <div>
                                <dt>{t("team.fieldVersion")}</dt>
                                <dd>v{version}</dd>
                            </div>
                            <div>
                                <dt>{t("team.fieldCreated")}</dt>
                                <dd>{formatDateTime(current.created_at)}</dd>
                            </div>
                            <div>
                                <dt>{t("team.fieldUpdated")}</dt>
                                <dd>{formatDateTime(current.updated_at)}</dd>
                            </div>
                        </dl>
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            className="poph-team-copy"
                            icon={<IconCopy size={14} aria-hidden="true" />}
                            onClick={() => void copyId()}
                        >
                            {copied ? t("team.copiedId") : t("team.copyId")}
                        </SofaButton>
                    </section>
                )}
            </form>
        </SofaDrawer>
    );
}
