import {
    IconAlertTriangle,
    IconTrash,
    SofaButton,
    SofaField,
    SofaInput,
    SofaSkeleton,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import {
    MAX_LABEL_LENGTH,
    type DocumentField,
    type FieldLabelError,
    type FieldType,
} from "./fieldState";

export type FieldsPanelProps = {
    fields: DocumentField[];
    labels: Record<string, string>;
    errors: Record<string, FieldLabelError | null>;
    selectedKey: string | null;
    overlapNames: string[];
    readOnly: boolean;
    locked: boolean;
    loading: boolean;
    nameInputId: string;
    onSelect: (key: string) => void;
    onRename: (key: string, value: string) => void;
    onNameBlur: (key: string) => void;
    onChangeType: (key: string, type: FieldType) => void;
    onDelete: (key: string) => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function groupByPage(fields: DocumentField[]): Array<{ page: number; fields: DocumentField[] }> {
    const groups: Array<{ page: number; fields: DocumentField[] }> = [];
    for (const field of fields) {
        const last = groups[groups.length - 1];
        if (last && last.page === field.page) {
            last.fields.push(field);
        } else {
            groups.push({ page: field.page, fields: [field] });
        }
    }
    return groups;
}

export function FieldsPanel({
    fields,
    labels,
    errors,
    selectedKey,
    overlapNames,
    readOnly,
    locked,
    loading,
    nameInputId,
    onSelect,
    onRename,
    onNameBlur,
    onChangeType,
    onDelete,
}: FieldsPanelProps) {
    const { translate: t } = useI18n();

    if (loading) {
        return (
            <aside
                className="poph-doc-fields__side"
                aria-label={t("documentFields.panelLabel")}
            >
                <div
                    className="poph-doc-fields__side-skeleton"
                    role="status"
                    aria-busy="true"
                    aria-label={t("documentFields.loadingFields")}
                >
                    <SofaSkeleton lines={6} height={18} />
                </div>
            </aside>
        );
    }

    const selectedField = fields.find((field) => field.key === selectedKey) ?? null;
    const groups = groupByPage(fields);
    const selectedLabel =
        selectedField === null
            ? ""
            : (labels[selectedField.key] ?? selectedField.label);
    const selectedError = selectedField === null ? null : (errors[selectedField.key] ?? null);
    const errorMessage =
        selectedError === "empty"
            ? t("documentFields.nameEmpty")
            : selectedError === "too_long"
              ? t("documentFields.nameTooLong", { limit: MAX_LABEL_LENGTH })
              : selectedError === "duplicate"
                ? t("documentFields.nameDuplicate")
                : undefined;
    const typeLabelFor = (type: FieldType) =>
        type === "text" ? t("documentFields.typeText") : t("documentFields.typeMark");

    return (
        <aside className="poph-doc-fields__side" aria-label={t("documentFields.panelLabel")}>
            <div className="poph-doc-fields__side-scroll">
                <section
                    className="poph-doc-fields__list"
                    aria-label={t("documentFields.fieldsListLabel")}
                >
                    <h2 className="poph-doc-fields__side-title">
                        {t("documentFields.fieldCount", { count: fields.length })}
                    </h2>
                    {fields.length === 0 ? (
                        <p className="poph-doc-fields__side-hint">
                            {readOnly
                                ? t("documentFields.emptyReadOnly")
                                : t("documentFields.emptyList")}
                        </p>
                    ) : (
                        groups.map((group) => {
                            const headingId = `${nameInputId}-page-${group.page}`;
                            return (
                                <div
                                    key={group.page}
                                    className="poph-doc-fields__group"
                                    role="group"
                                    aria-labelledby={headingId}
                                >
                                    <h3
                                        id={headingId}
                                        className="poph-doc-fields__group-title"
                                    >
                                        {t("documentFields.pageGroup", { page: group.page })}
                                    </h3>
                                    <ul className="poph-doc-fields__list-items">
                                        {group.fields.map((field) => {
                                            const selected = field.key === selectedKey;
                                            const label =
                                                labels[field.key] ?? field.label;
                                            const hasError = Boolean(errors[field.key]);
                                            return (
                                                <li key={field.key}>
                                                    <button
                                                        type="button"
                                                        className={
                                                            selected
                                                                ? "poph-doc-fields__list-item poph-doc-fields__list-item--selected"
                                                                : "poph-doc-fields__list-item"
                                                        }
                                                        aria-pressed={selected}
                                                        data-field-key={field.key}
                                                        data-invalid={hasError || undefined}
                                                        onClick={() => onSelect(field.key)}
                                                    >
                                                        <span
                                                            className="poph-doc-fields__type-glyph"
                                                            aria-hidden="true"
                                                        >
                                                            {field.type === "text" ? "T" : "X"}
                                                        </span>
                                                        <span className="poph-doc-fields__list-name">
                                                            {label.trim() === ""
                                                                ? t("documentFields.unnamedField")
                                                                : label}
                                                        </span>
                                                        {hasError ? (
                                                            <span
                                                                className="poph-doc-fields__row-error"
                                                                aria-hidden="true"
                                                            >
                                                                !
                                                            </span>
                                                        ) : null}
                                                    </button>
                                                </li>
                                            );
                                        })}
                                    </ul>
                                </div>
                            );
                        })
                    )}
                </section>

                <section className="poph-doc-fields__field-editor">
                    {selectedField === null ? (
                        <p className="poph-doc-fields__side-hint">
                            {t("documentFields.selectFieldHint")}
                        </p>
                    ) : readOnly ? (
                        <dl className="poph-doc-fields__readonly">
                            <dt>{t("documentFields.nameLabel")}</dt>
                            <dd>
                                {selectedLabel.trim() === ""
                                    ? t("documentFields.unnamedField")
                                    : selectedLabel}
                            </dd>
                            <dt>{t("documentFields.typeLabel")}</dt>
                            <dd>{typeLabelFor(selectedField.type)}</dd>
                        </dl>
                    ) : (
                        <>
                            <SofaField
                                label={t("documentFields.nameLabel")}
                                hint={t("documentFields.nameHint", {
                                    limit: MAX_LABEL_LENGTH,
                                })}
                                error={errorMessage}
                                htmlFor={nameInputId}
                            >
                                {(control) => (
                                    <SofaInput
                                        {...withoutDescribedBy(control)}
                                        value={selectedLabel}
                                        autoComplete="off"
                                        disabled={locked}
                                        invalid={Boolean(errorMessage)}
                                        onChange={(event) =>
                                            onRename(selectedField.key, event.target.value)
                                        }
                                        onBlur={() => onNameBlur(selectedField.key)}
                                    />
                                )}
                            </SofaField>
                            <SofaField
                                label={t("documentFields.typeLabel")}
                                htmlFor={`${nameInputId}-type`}
                            >
                                {(control) => (
                                    <SofaSelect
                                        {...withoutDescribedBy(control)}
                                        value={selectedField.type}
                                        disabled={locked}
                                        onChange={(event) =>
                                            onChangeType(
                                                selectedField.key,
                                                event.target.value as FieldType,
                                            )
                                        }
                                    >
                                        <option value="text">
                                            {t("documentFields.typeText")}
                                        </option>
                                        <option value="boolean">
                                            {t("documentFields.typeMark")}
                                        </option>
                                    </SofaSelect>
                                )}
                            </SofaField>
                            {overlapNames.length > 0 && (
                                <p className="poph-doc-fields__overlap">
                                    <IconAlertTriangle size={14} aria-hidden="true" />
                                    <span>
                                        {t("documentFields.overlapWarning", {
                                            names: overlapNames.join(", "),
                                        })}
                                    </span>
                                </p>
                            )}
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                icon={<IconTrash size={14} aria-hidden="true" />}
                                disabled={locked}
                                onClick={() => onDelete(selectedField.key)}
                            >
                                {t("documentFields.deleteField")}
                            </SofaButton>
                        </>
                    )}
                </section>
            </div>
        </aside>
    );
}
