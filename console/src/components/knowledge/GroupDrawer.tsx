import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Agente } from "../../api/agents";
import {
    LIMIT_GROUP_NAME,
    createGroup,
    linkGroup,
    updateGroup,
    type KnowledgeGroup,
} from "../../api/knowledge";
import { useI18n } from "../../i18n";
import { agentInitials } from "./libraryData";

export type GroupPrefill = { name: string; description: string };

export type GroupDrawerProps = {
    orgId: string;
    open: boolean;
    group: KnowledgeGroup | null;
    prefill: GroupPrefill | null;
    agents: Agente[];
    onClose: () => void;
    onCreated: (group: KnowledgeGroup, warning: string | null) => void;
    onUpdated: (group: KnowledgeGroup) => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function apiMessage(failure: ApiError, t: ReturnType<typeof useI18n>["translate"]): string {
    return t("agentKnowledgeTab.apiError", {
        message: failure.message,
        code: failure.code,
    });
}

export function GroupDrawer({
    orgId,
    open,
    group,
    prefill,
    agents,
    onClose,
    onCreated,
    onUpdated,
}: GroupDrawerProps) {
    const { translate: t } = useI18n();
    const editing = group !== null;
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [status, setStatus] = useState("active");
    const [linked, setLinked] = useState<string[]>([]);
    const [created, setCreated] = useState<KnowledgeGroup | null>(null);
    const [errors, setErrors] = useState<{ name?: string }>({});
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!open) return;
        setName(group?.name ?? prefill?.name ?? "");
        setDescription(group?.description ?? prefill?.description ?? "");
        setStatus(group?.status ?? "active");
        setLinked([]);
        setCreated(null);
        setErrors({});
        setGeneral(null);
        setConflict(null);
        setBusy(false);
    }, [open, group, prefill]);

    const toggleAgent = (id: string) => {
        setLinked((current) =>
            current.includes(id)
                ? current.filter((entry) => entry !== id)
                : [...current, id],
        );
    };

    async function save(event?: FormEvent) {
        event?.preventDefault();
        if (busy) return;
        const fresh: { name?: string } = {};
        if (name.trim() === "") {
            fresh.name = t("library.groupNameRequired");
        } else if (name.trim().length > LIMIT_GROUP_NAME) {
            fresh.name = t("library.groupNameTooLong", { limit: LIMIT_GROUP_NAME });
        }
        setErrors(fresh);
        setGeneral(null);
        setConflict(null);
        if (Object.keys(fresh).length > 0) return;

        setBusy(true);
        try {
            if (editing) {
                const changed = await updateGroup(orgId, group.id, group.version, {
                    name: name.trim(),
                    description: description.trim(),
                    status,
                });
                onUpdated(changed);
                onClose();
                return;
            }

            if (created !== null) {
                onClose();
                return;
            }

            const freshGroup = await createGroup(orgId, {
                name: name.trim(),
                description: description.trim(),
            });
            setCreated(freshGroup);
            let failed = 0;
            let warning: string | null = null;
            for (const agentId of linked) {
                try {
                    const notice = await linkGroup(orgId, agentId, freshGroup.id);
                    warning = warning ?? notice;
                } catch {
                    failed += 1;
                }
            }
            onCreated(freshGroup, warning);
            if (failed > 0) {
                setGeneral(
                    t("library.linksFailed") + ` (${failed}/${linked.length})`,
                );
                return;
            }
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && editing) {
                setConflict(
                    t("knowledge.groupConflictWithVersion", {
                        version: group.version,
                    }),
                );
                return;
            }
            if (failure instanceof ApiError) {
                if (failure.status === 400 || failure.status === 422) {
                    setErrors({ name: failure.message });
                    return;
                }
                setGeneral(
                    editing
                        ? apiMessage(failure, t)
                        : t("library.groupCreateFailed") + `: ${apiMessage(failure, t)}`,
                );
                return;
            }
            setGeneral(
                editing ? t("library.groupSaveFailed") : t("library.groupCreateFailed"),
            );
        } finally {
            setBusy(false);
        }
    }

    const title = editing ? t("library.groupEditTitle") : t("library.groupCreateTitle");

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={title}
            description={
                editing
                    ? t("library.groupEditDescription")
                    : t("library.groupCreateDescription")
            }
            closeLabel={t("library.groupClose")}
            size="lg"
            className="poph-klib-drawer"
            footer={
                created !== null ? (
                    <SofaButton variant="primary" onClick={onClose}>
                        {t("library.groupClose")}
                    </SofaButton>
                ) : (
                    <>
                        <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                            {t("common.cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            type="button"
                            loading={busy}
                            onClick={() => void save()}
                        >
                            {editing ? t("library.groupSave") : t("library.groupCreate")}
                        </SofaButton>
                    </>
                )
            }
        >
            <form className="poph-klib-form" onSubmit={(event) => void save(event)} noValidate>
                {conflict !== null && (
                    <SofaBanner tone="warn" title={t("knowledge.conflictTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {general !== null && (
                    <SofaBanner
                        tone="danger"
                        title={
                            created !== null
                                ? t("library.linksFailed")
                                : editing
                                  ? t("library.groupSaveFailed")
                                  : t("library.groupCreateFailed")
                        }
                    >
                        {general}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("library.groupName")}
                    hint={t("library.groupNameHint")}
                    error={errors.name}
                    required
                    htmlFor="poph-klib-grupo-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            disabled={created !== null}
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={t("library.groupDescription")}
                    hint={t("library.groupDescriptionHint")}
                    htmlFor="poph-klib-grupo-descricao"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={description}
                            rows={4}
                            disabled={created !== null}
                            onChange={(event) => setDescription(event.target.value)}
                        />
                    )}
                </SofaField>

                {editing && (
                    <SofaField
                        label={t("knowledge.statusLabel")}
                        hint={t("knowledge.groupStatusHint")}
                        htmlFor="poph-klib-grupo-situacao"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={status}
                                onChange={(event) => setStatus(event.target.value)}
                            >
                                <option value="active">
                                    {t("agentKnowledgeTab.statusActive")}
                                </option>
                                <option value="inactive">
                                    {t("agentKnowledgeTab.statusInactive")}
                                </option>
                                <option value="archived">
                                    {t("agentKnowledgeTab.statusArchived")}
                                </option>
                            </SofaSelect>
                        )}
                    </SofaField>
                )}

                {!editing && created === null && (
                    <div className="poph-klib-agent-pick">
                        <p className="poph-klib-agent-pick__title">
                            {t("library.groupAgentsTitle")}
                        </p>
                        <p className="poph-klib-agent-pick__hint">
                            {t("library.groupAgentsHint")}
                        </p>
                        {agents.length === 0 ? (
                            <p className="poph-klib-agent-pick__empty">
                                {t("library.linksEmptyBody")}
                            </p>
                        ) : (
                            <div className="poph-klib-agent-pick__list">
                                {agents.map((agent) => (
                                    <SofaCheckbox
                                        key={agent.id}
                                        className="poph-klib-agent-pick__row"
                                        label={
                                            <span className="poph-klib-agent-pick__identity">
                                                <span
                                                    className="poph-klib-avatar"
                                                    aria-hidden="true"
                                                >
                                                    {agentInitials(agent.name)}
                                                </span>
                                                <span className="poph-klib-agent-pick__name">
                                                    {agent.name}
                                                </span>
                                            </span>
                                        }
                                        description={
                                            agent.description !== ""
                                                ? agent.description
                                                : agent.slug
                                        }
                                        checked={linked.includes(agent.id)}
                                        onChange={() => toggleAgent(agent.id)}
                                    />
                                ))}
                            </div>
                        )}
                    </div>
                )}
            </form>
        </SofaDrawer>
    );
}
