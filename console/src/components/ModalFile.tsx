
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
import { ApiError } from "../api/client";
import {
    LIMIT_FILE_BYTES,
    LIMIT_FILE_DESCRIPTION,
    LIMIT_FILE_NAME,
    sendFile,
    sizeInMb,
    type LibraryFile,
} from "../api/files";
import { translate, useI18n } from "../i18n";

const ACCEPTED_KINDS =
    ".pdf,.docx,.xlsx,.xls,.pptx,image/jpeg,image/png,image/webp,image/gif";

export type ModalFileProps = {
    org: string;
    agent: string;
    opened: boolean;
    onClose: () => void;
    onSend: (file: LibraryFile) => void;
};

type Errors = { file?: string; name?: string; description?: string };

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function excessReadable(bytes: number): string {
    const excesso = bytes - LIMIT_FILE_BYTES;
    if (excesso < 1024 * 1024) {
        return `${Math.max(1, Math.ceil(excesso / 1024))} KB`;
    }
    return sizeInMb(excesso);
}

export function errorSize(bytes: number): string | null {
    if (bytes === 0) return translate("files.fileEmpty");
    if (bytes > LIMIT_FILE_BYTES) {
        return translate("files.fileTooLarge", { excess: excessReadable(bytes) });
    }
    return null;
}

export function ModalFile({ org, agent, opened: isOpen, onClose, onSend }: ModalFileProps) {
    const { translate: t } = useI18n();
    const [chosen, setChosen] = useState<File | null>(null);
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!isOpen) return;
        setChosen(null);
        setName("");
        setDescription("");
        setErrors({});
        setErrorGeneral(null);
        setSending(false);
    }, [isOpen]);

    function onChoose(file: File | null) {
        setChosen(file);
        setErrorGeneral(null);
        if (!file) {
            setErrors((current) => ({ ...current, file: undefined }));
            return;
        }
        setErrors((current) => ({ ...current, file: errorSize(file.size) ?? undefined }));
    }

    function validate(): Errors {
        const freshItems: Errors = {};
        if (!chosen) {
            freshItems.file = t("files.chooseFile");
        } else {
            const size = errorSize(chosen.size);
            if (size) freshItems.file = size;
        }
        if (name.trim().length > LIMIT_FILE_NAME) {
            freshItems.name = t("files.nameTooLong", { limit: LIMIT_FILE_NAME });
        }
        if (description.trim().length > LIMIT_FILE_DESCRIPTION) {
            freshItems.description = t("files.descriptionTooLong", {
                limit: LIMIT_FILE_DESCRIPTION,
            });
        }
        return freshItems;
    }

    async function send(event?: FormEvent) {
        event?.preventDefault();
        const freshItems = validate();
        setErrors(freshItems);
        setErrorGeneral(null);
        if (Object.keys(freshItems).length > 0 || !chosen) return;

        setSending(true);
        try {
            const created = await sendFile(org, agent, chosen, name, description);
            onSend(created);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError) {
                const details = failure.details as Record<string, unknown> | null | undefined;
                const reason =
                    typeof details?.["reason"] === "string" ? details["reason"] : null;
                if (reason && failure.status === 400) {
                    setErrors({ file: reason });
                    return;
                }
                setErrorGeneral(t("files.apiErrorWithCode", {
                    message: failure.message,
                    code: failure.code,
                }));
                return;
            }
            setErrorGeneral(t("files.uploadUnexpected"));
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={t("files.uploadTitle")}
            description={t("files.uploadDescription")}
            closeLabel={t("files.uploadClose")}
            size="md"
            id="poph-formulario-arquivo"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        onClick={() => void send()}
                        loading={sending}
                    >
                        {t("files.upload")}
                    </SofaButton>
                </>
            }
        >
            <form
                id="poph-form-arquivo"
                className="poph-stack"
                style={{ gap: "var(--pop-spacing-lg)" }}
                onSubmit={(event) => void send(event)}
                noValidate
            >
                {errorGeneral && (
                    <SofaBanner tone="danger" title={t("files.uploadFailedTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("files.fileLabel")}
                    hint={t("files.fileHint")}
                    error={errors.file}
                    required
                    htmlFor="poph-arquivo-escolha"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            type="file"
                            accept={ACCEPTED_KINDS}
                            invalid={Boolean(errors.file)}
                            onChange={(event) =>
                                onChoose(event.target.files?.[0] ?? null)
                            }
                        />
                    )}
                </SofaField>
                {chosen && !errors.file && (
                    <p className="poph-mono-muted" style={{ margin: 0 }}>
                        {t("files.chosenFile", {
                            name: chosen.name,
                            size: sizeInMb(chosen.size),
                        })}
                    </p>
                )}

                <SofaField
                    label={t("files.nameLabel")}
                    hint={t("files.nameHint", { limit: LIMIT_FILE_NAME })}
                    error={errors.name}
                    htmlFor="poph-arquivo-nome"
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
                    label={t("files.descriptionLabel")}
                    hint={t("files.descriptionHint", { limit: LIMIT_FILE_DESCRIPTION })}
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
