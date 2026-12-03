
import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../api/client";
import { useI18n } from "../i18n";
import {
    updateStructure,
    createStructure,
    getStructure,
    type StructureRecord,
    type StructureType,
} from "../api/structure";

const SITUATIONS = [
    { value: "active", key: "structure.statusActive" as const },
    { value: "inactive", key: "structure.statusInactive" as const },
    { value: "archived", key: "structure.statusArchived" as const },
];

export type ModalStructureProps = {
    kind: StructureType;
    org: string;
    opened: boolean;
    onClose: () => void;
    registration: StructureRecord | null;
    onSave: (registration: StructureRecord) => void;
};

type Errors = {
    name?: string;
    description?: string;
    situation?: string;
};

const FIELDS_API: Record<string, keyof Errors> = {
    name: "name",
    description: "description",
    status: "situation",
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function ModalStructure({
    kind,
    org,
    opened: isOpen,
    onClose,
    registration,
    onSave,
}: ModalStructureProps) {
    const { translate } = useI18n();
    const editing = registration !== null;
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [situation, setSituation] = useState("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!isOpen) return;
        setName(registration?.name ?? "");
        setDescription(registration?.description ?? "");
        setSituation(registration?.status ?? "active");
        setVersion(registration?.version ?? 0);
        setErrors({});
        setErrorGeneral(null);
        setConflict(null);
        setSending(false);
    }, [isOpen, registration]);

    function validate(): Errors {
        const freshItems: Errors = {};
        if (!name.trim()) {
            freshItems.name =
                kind === "category"
                    ? translate("structure.validationCategoryNameRequired")
                    : translate("structure.validationDepartmentNameRequired");
        } else if (name.trim().length > 120) {
            freshItems.name = translate("structure.validationNameMaxLength");
        }
        return freshItems;
    }

    function showErrorApi(failure: ApiError) {
        const details = failure.details as Record<string, unknown> | null | undefined;
        const field = typeof details?.["field"] === "string" ? details["field"] : undefined;
        const reason =
            typeof details?.["reason"] === "string" ? details["reason"] : failure.message;
        const target = field ? FIELDS_API[field] : undefined;
        if (target) {
            setErrors({ [target]: reason });
            return;
        }
        setErrorGeneral(failure.message);
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const freshItems = validate();
        setErrors(freshItems);
        setErrorGeneral(null);
        setConflict(null);
        if (Object.keys(freshItems).length > 0) return;

        setSending(true);
        try {
            if (!registration) {
                const created = await createStructure(kind, org, {
                    name: name.trim(),
                    description: description,
                });
                onSave(created);
                onClose();
                return;
            }

            const changed = await updateStructure(kind, org, registration.id, version, {
                name: name.trim(),
                description: description,
                status: situation,
            });
            onSave(changed);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && registration) {
                let versionCurrent: number | undefined;
                try {
                    const current = await getStructure(kind, org, registration.id);
                    versionCurrent = current.version;
                } catch {
                }
                if (typeof versionCurrent === "number") setVersion(versionCurrent);
                const versionText =
                    typeof versionCurrent === "number"
                        ? translate("structure.conflictVersionSuffix", { version: versionCurrent })
                        : "";
                setConflict(
                    kind === "category"
                        ? translate("structure.conflictCategory", { version: versionText })
                        : translate("structure.conflictDepartment", { version: versionText }),
                );
                return;
            }
            if (failure instanceof ApiError) {
                showErrorApi(failure);
                return;
            }
            setErrorGeneral(
                kind === "category"
                    ? translate("structure.unexpectedSaveCategoryError")
                    : translate("structure.unexpectedSaveDepartmentError"),
            );
        } finally {
            setSending(false);
        }
    }

    const title = editing
        ? kind === "category"
            ? translate("structure.modalTitleEditCategory")
            : translate("structure.modalTitleEditDepartment")
        : kind === "category"
          ? translate("structure.modalTitleNewCategory")
          : translate("structure.modalTitleNewDepartment");

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={title}
            description={
                editing
                    ? translate("structure.modalDescriptionEdit", { name: registration?.name ?? "" })
                    : kind === "category"
                      ? translate("structure.modalDescriptionNewCategory")
                      : translate("structure.modalDescriptionNewDepartment")
            }
            closeLabel={
                kind === "category"
                    ? translate("structure.modalCloseCategory")
                    : translate("structure.modalCloseDepartment")
            }
            size="md"
            id={`poph-formulario-${kind}`}
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {translate("structure.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        onClick={() => void save()}
                        loading={sending}
                    >
                        {editing
                            ? translate("structure.saveChanges")
                            : kind === "category"
                              ? translate("structure.createCategory")
                              : translate("structure.createDepartment")}
                    </SofaButton>
                </>
            }
        >
            <form
                id={`poph-form-${kind}`}
                className="poph-stack"
                style={{ gap: "var(--pop-spacing-lg)" }}
                onSubmit={(event) => void save(event)}
                noValidate
            >
                {conflict && (
                    <SofaBanner tone="warn" title={translate("structure.bannerOutdatedTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {errorGeneral && (
                    <SofaBanner tone="danger" title={translate("structure.bannerSaveErrorTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={translate("structure.fieldNameLabel")}
                    hint={translate("structure.fieldNameHint")}
                    error={errors.name}
                    required
                    htmlFor={`poph-${kind}-nome`}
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
                    label={translate("structure.fieldDescriptionLabel")}
                    hint={translate("structure.fieldDescriptionHint")}
                    error={errors.description}
                    htmlFor={`poph-${kind}-descricao`}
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

                {editing && (
                    <SofaField
                        label={translate("structure.fieldStatusLabel")}
                        hint={translate("structure.fieldStatusHint")}
                        error={errors.situation}
                        htmlFor={`poph-${kind}-situacao`}
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={situation}
                                onChange={(event) => setSituation(event.target.value)}
                            >
                                {SITUATIONS.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {translate(option.key)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                )}
            </form>
        </SofaModal>
    );
}
