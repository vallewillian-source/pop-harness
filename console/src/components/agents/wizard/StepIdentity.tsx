import { useRef } from "react";
import {
    IconClose,
    IconPlus,
    SofaButton,
    SofaField,
    SofaIconButton,
    SofaInput,
    SofaSelect,
} from "@sofacoding/sofa-ui";
import type { Departamento } from "../../../api/structure";
import { useI18n } from "../../../i18n";
import { initialsOf, type WizardDraft, type WizardErrors } from "./wizardTypes";

export type StepIdentityProps = {
    draft: WizardDraft;
    errors: WizardErrors;
    departments: Departamento[];
    departmentsLoading: boolean;
    departmentsError: boolean;
    onRetryDepartments: () => void;
    onPatch: (patch: Partial<WizardDraft>) => void;
    onPhotoFile: (file: File) => void;
    onRemovePhoto: () => void;
    onNewDepartment: () => void;
};

export function StepIdentity({
    draft,
    errors,
    departments,
    departmentsLoading,
    departmentsError,
    onRetryDepartments,
    onPatch,
    onPhotoFile,
    onRemovePhoto,
    onNewDepartment,
}: StepIdentityProps) {
    const { translate: t } = useI18n();
    const fileInput = useRef<HTMLInputElement>(null);

    return (
        <div className="poph-wz-step poph-wz-step--identity">
            <h2 className="poph-wz-card__title">{t("agentWizard.step1Title")}</h2>
            <p className="poph-wz-card__subtitle">{t("agentWizard.step1Subtitle")}</p>

            <SofaField
                label={t("agentWizard.nameLabel")}
                hint={t("agentWizard.nameHint")}
                error={errors.name}
                required
            >
                {({ id, describedBy, invalid, required }) => (
                    <SofaInput
                        id={id}
                        value={draft.name}
                        autoFocus
                        maxLength={120}
                        autoComplete="off"
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        onChange={(event) => onPatch({ name: event.target.value })}
                    />
                )}
            </SofaField>

            <SofaField label={t("agentWizard.roleLabel")} hint={t("agentWizard.roleHint")}>
                {({ id, describedBy, invalid, required }) => (
                    <SofaInput
                        id={id}
                        value={draft.role}
                        maxLength={120}
                        autoComplete="off"
                        placeholder={t("agentWizard.rolePlaceholder")}
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        onChange={(event) => onPatch({ role: event.target.value })}
                    />
                )}
            </SofaField>

            <div className="poph-wz-field-group">
                <SofaField
                    label={t("agentWizard.departmentLabel")}
                    hint={t("agentWizard.departmentHint")}
                    error={errors.department}
                    required
                >
                    {({ id, describedBy, invalid, required }) => (
                        <div className="poph-wz-inline">
                            <SofaSelect
                                id={id}
                                value={draft.department}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                disabled={departmentsLoading || departments.length === 0}
                                onChange={(event) =>
                                    onPatch({ department: event.target.value })
                                }
                            >
                                <option value="">
                                    {departmentsLoading
                                        ? t("agentWizard.loading")
                                        : t("agentWizard.departmentPlaceholder")}
                                </option>
                                {departments.map((department) => (
                                    <option key={department.id} value={department.id}>
                                        {department.name}
                                    </option>
                                ))}
                            </SofaSelect>
                            <SofaButton
                                variant="secondary"
                                size="md"
                                className="poph-wz-inline__action"
                                icon={<IconPlus size={14} />}
                                onClick={onNewDepartment}
                            >
                                {t("agentWizard.newDepartment")}
                            </SofaButton>
                        </div>
                    )}
                </SofaField>
                {departmentsError ? (
                    <p className="poph-wz-note poph-wz-note--error">
                        {t("agentWizard.departmentsError")}{" "}
                        <button
                            type="button"
                            className="poph-wz-link"
                            onClick={onRetryDepartments}
                        >
                            {t("agentWizard.retry")}
                        </button>
                    </p>
                ) : null}
                {!departmentsLoading && !departmentsError && departments.length === 0 ? (
                    <p className="poph-wz-note">{t("agentWizard.departmentEmpty")}</p>
                ) : null}
            </div>

            <div className="poph-wz-avatar-row">
                <span className="poph-wz-avatar" aria-hidden="true">
                    {draft.photo === null ? (
                        <span className="poph-wz-avatar__inner">{initialsOf(draft.name)}</span>
                    ) : (
                        <img className="poph-wz-avatar__photo" src={draft.photo} alt="" />
                    )}
                </span>
                <span className="poph-wz-avatar-row__texts">
                    <span className="poph-wz-avatar-row__title">
                        {t("agentWizard.avatarTitle")}
                    </span>
                    <span className="poph-wz-avatar-row__hint">
                        {draft.photo === null
                            ? t("agentWizard.avatarHint")
                            : t("agentWizard.avatarPending")}
                    </span>
                </span>
                <span className="poph-wz-avatar-row__actions">
                    <input
                        ref={fileInput}
                        type="file"
                        accept="image/*"
                        className="poph-wz-visually-hidden"
                        tabIndex={-1}
                        onChange={(event) => {
                            const file = event.target.files?.[0];
                            if (file !== undefined) onPhotoFile(file);
                            event.target.value = "";
                        }}
                    />
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        onClick={() => fileInput.current?.click()}
                    >
                        {t("agentWizard.avatarUpload")}
                    </SofaButton>
                    {draft.photo === null ? null : (
                        <SofaIconButton
                            label={t("agentWizard.avatarRemove")}
                            size={28}
                            onClick={onRemovePhoto}
                        >
                            <IconClose size={14} />
                        </SofaIconButton>
                    )}
                </span>
            </div>
        </div>
    );
}
