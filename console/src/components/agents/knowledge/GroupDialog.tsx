import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import {
    LIMIT_GROUP_NAME,
    createGroup,
    type KnowledgeGroup,
} from "../../../api/knowledge";
import { useI18n } from "../../../i18n";

export type GroupDialogProps = {
    orgId: string;
    open: boolean;
    onClose: () => void;
    onCreated: (group: KnowledgeGroup) => void;
};

type Errors = { name?: string; description?: string };

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function GroupDialog({ orgId, open, onClose, onCreated }: GroupDialogProps) {
    const { translate: t } = useI18n();
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!open) return;
        setName("");
        setDescription("");
        setErrors({});
        setErrorGeneral(null);
        setSending(false);
    }, [open]);

    function validate(): Errors {
        const fresh: Errors = {};
        if (name.trim() === "") {
            fresh.name = t("agentKnowledgeTab.groupNameRequired");
        } else if (name.trim().length > LIMIT_GROUP_NAME) {
            fresh.name = t("agentKnowledgeTab.groupNameTooLong", { limit: LIMIT_GROUP_NAME });
        }
        return fresh;
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const fresh = validate();
        setErrors(fresh);
        setErrorGeneral(null);
        if (Object.keys(fresh).length > 0) return;

        setSending(true);
        try {
            const created = await createGroup(orgId, {
                name: name.trim(),
                description: description.trim(),
            });
            onCreated(created);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError) {
                const details = failure.details as Record<string, unknown> | null | undefined;
                const reason =
                    typeof details?.["reason"] === "string"
                        ? details["reason"]
                        : failure.message;
                if (failure.status === 400 || failure.status === 422) {
                    setErrors({ name: reason });
                    return;
                }
                setErrorGeneral(
                    t("agentKnowledgeTab.apiError", {
                        message: failure.message,
                        code: failure.code,
                    }),
                );
                return;
            }
            setErrorGeneral(t("agentKnowledgeTab.groupCreateFailed"));
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !sending) onClose();
            }}
            title={t("agentKnowledgeTab.groupNewTitle")}
            description={t("agentKnowledgeTab.groupNewDescription")}
            closeLabel={t("agentKnowledgeTab.groupClose")}
            size="sm"
            id="poph-grupo-form"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        loading={sending}
                        onClick={() => void save()}
                    >
                        {t("agentKnowledgeTab.groupCreate")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-knw__form" onSubmit={(event) => void save(event)} noValidate>
                {errorGeneral !== null && (
                    <SofaBanner tone="danger" title={t("agentKnowledgeTab.groupCreateFailed")}>
                        {errorGeneral}
                    </SofaBanner>
                )}
                <SofaField
                    label={t("agentKnowledgeTab.groupName")}
                    hint={t("agentKnowledgeTab.groupNameHint", { limit: LIMIT_GROUP_NAME })}
                    error={errors.name}
                    required
                    htmlFor="poph-grupo-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaField
                    label={t("agentKnowledgeTab.groupDescription")}
                    hint={t("agentKnowledgeTab.groupDescriptionHint")}
                    error={errors.description}
                    htmlFor="poph-grupo-descricao"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={description}
                            rows={3}
                            onChange={(event) => setDescription(event.target.value)}
                        />
                    )}
                </SofaField>
            </form>
        </SofaModal>
    );
}
