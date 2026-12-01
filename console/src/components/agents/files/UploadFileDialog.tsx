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
    LIMIT_FILE_BYTES,
    LIMIT_FILE_DESCRIPTION,
    LIMIT_FILE_NAME,
    sendFile,
    type LibraryFile,
} from "../../../api/files";
import { useI18n } from "../../../i18n";
import { excessSize, readableSize } from "./format";

export type UploadFileDialogProps = {
    orgId: string;
    agentId: string;
    open: boolean;
    onClose: () => void;
    onUploaded: (file: LibraryFile) => void;
};

type Errors = { file?: string; name?: string; description?: string };

const ACCEPT = ".pdf,.docx,.xlsx,.xls,.pptx,image/jpeg,image/png,image/webp,image/gif";

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function UploadFileDialog({
    orgId,
    agentId,
    open,
    onClose,
    onUploaded,
}: UploadFileDialogProps) {
    const { translate: t } = useI18n();
    const [chosen, setChosen] = useState<File | null>(null);
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!open) return;
        setChosen(null);
        setName("");
        setDescription("");
        setErrors({});
        setErrorGeneral(null);
        setSending(false);
    }, [open]);

    function sizeError(bytes: number): string | null {
        if (bytes === 0) return t("agentFilesTab.fileEmpty");
        if (bytes > LIMIT_FILE_BYTES) {
            return t("agentFilesTab.fileTooLarge", {
                excess: excessSize(bytes, LIMIT_FILE_BYTES),
            });
        }
        return null;
    }

    function choose(file: File | null) {
        setChosen(file);
        setErrorGeneral(null);
        setErrors((current) => ({
            ...current,
            file: file === null ? undefined : (sizeError(file.size) ?? undefined),
        }));
    }

    function validate(): Errors {
        const fresh: Errors = {};
        if (chosen === null) {
            fresh.file = t("agentFilesTab.fileRequired");
        } else {
            const problem = sizeError(chosen.size);
            if (problem !== null) fresh.file = problem;
        }
        if (name.trim().length > LIMIT_FILE_NAME) {
            fresh.name = t("agentFilesTab.nameTooLong", { limit: LIMIT_FILE_NAME });
        }
        if (description.trim().length > LIMIT_FILE_DESCRIPTION) {
            fresh.description = t("agentFilesTab.descriptionTooLong", {
                limit: LIMIT_FILE_DESCRIPTION,
            });
        }
        return fresh;
    }

    async function send(event?: FormEvent) {
        event?.preventDefault();
        const fresh = validate();
        setErrors(fresh);
        setErrorGeneral(null);
        if (Object.keys(fresh).length > 0 || chosen === null) return;

        setSending(true);
        try {
            const created = await sendFile(orgId, agentId, chosen, name, description);
            onUploaded(created);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError) {
                const details = failure.details as Record<string, unknown> | null | undefined;
                const reason =
                    typeof details?.["reason"] === "string" ? details["reason"] : null;
                if (reason !== null && failure.status === 400) {
                    setErrors({ file: reason });
                    return;
                }
                setErrorGeneral(
                    t("agentFilesTab.apiError", {
                        message: failure.message,
                        code: failure.code,
                    }),
                );
                return;
            }
            setErrorGeneral(t("agentFilesTab.uploadUnexpected"));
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
            title={t("agentFilesTab.uploadDialogTitle")}
            description={t("agentFilesTab.uploadDialogDescription")}
            closeLabel={t("agentFilesTab.uploadClose")}
            size="md"
            id="poph-arquivo-form"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        loading={sending}
                        onClick={() => void send()}
                    >
                        {t("agentFilesTab.uploadConfirm")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-files__form" onSubmit={(event) => void send(event)} noValidate>
                {errorGeneral !== null && (
                    <SofaBanner tone="danger" title={t("agentFilesTab.uploadFailedTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("agentFilesTab.fieldFile")}
                    hint={t("agentFilesTab.fieldFileHint")}
                    error={errors.file}
                    required
                    htmlFor="poph-arquivo-escolha"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            type="file"
                            accept={ACCEPT}
                            invalid={Boolean(errors.file)}
                            onChange={(event) => choose(event.target.files?.[0] ?? null)}
                        />
                    )}
                </SofaField>

                {chosen !== null && errors.file === undefined && (
                    <p className="poph-files__chosen">
                        {t("agentFilesTab.chosenFile", {
                            name: chosen.name,
                            size: readableSize(chosen.size),
                        })}
                    </p>
                )}

                <SofaField
                    label={t("agentFilesTab.fieldName")}
                    hint={t("agentFilesTab.fieldNameHint", { limit: LIMIT_FILE_NAME })}
                    error={errors.name}
                    htmlFor="poph-arquivo-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            placeholder={chosen?.name ?? ""}
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={t("agentFilesTab.fieldDescription")}
                    hint={t("agentFilesTab.fieldDescriptionHint", {
                        limit: LIMIT_FILE_DESCRIPTION,
                    })}
                    error={errors.description}
                    htmlFor="poph-arquivo-descricao"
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
