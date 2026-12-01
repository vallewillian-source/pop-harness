import { useState } from "react";
import {
    IconClose,
    IconPlus,
    SofaButton,
    SofaCard,
    SofaField,
    SofaIconButton,
    SofaInput,
    SofaSelect,
    SofaSwitch,
} from "@sofacoding/sofa-ui";
import { LIMIT_REASON, LIMIT_REASONS, type Routing } from "../../../api/routing";
import type { Departamento } from "../../../api/structure";
import { useI18n } from "../../../i18n";

export type HandoffCardProps = {
    draft: Routing;
    departments: Departamento[];
    errors: Record<string, string>;
    onChange: (partial: Partial<Routing>) => void;
    onCreateDepartment: () => void;
};

export function HandoffCard({
    draft,
    departments,
    errors,
    onChange,
    onCreateDepartment,
}: HandoffCardProps) {
    const { translate } = useI18n();
    const [reason, setReason] = useState("");
    const [reasonError, setReasonError] = useState("");
    const off = !draft.humanHandoff;
    const reasons = draft.reasons;
    const full = reasons.length >= LIMIT_REASONS;

    const options = departments.map((department) => ({
        value: department.id,
        label:
            department.status === "active"
                ? department.name
                : translate("agentServiceTab.departmentInactive", { name: department.name }),
    }));
    for (const id of [draft.defaultDepartment, draft.handoffDepartment]) {
        if (id && !options.some((option) => option.value === id)) {
            options.push({ value: id, label: translate("agentServiceTab.departmentNotFound") });
        }
    }

    const entries = reasons
        .map((text, index) => ({ text: text.trim(), index }))
        .filter((entry) => entry.text !== "");

    const addReason = () => {
        const trimmed = reason.trim();
        if (trimmed === "") {
            setReasonError(translate("agentServiceTab.reasonRequired"));
            return;
        }
        if (trimmed.length > LIMIT_REASON) {
            setReasonError(translate("agentServiceTab.validationReasonTooLong", { limit: LIMIT_REASON }));
            return;
        }
        if (full) {
            setReasonError(translate("agentServiceTab.reasonsFull", { limit: LIMIT_REASONS }));
            return;
        }
        setReason("");
        setReasonError("");
        onChange({ reasons: [...reasons, trimmed] });
    };

    const removeReason = (index: number) => {
        setReasonError("");
        onChange({ reasons: reasons.filter((_, position) => position !== index) });
    };

    return (
        <SofaCard className="poph-svc__handoff">
            <div className="poph-svc__handoff-top">
                <div className="poph-svc__handoff-titles">
                    <h3 className="poph-svc__handoff-title">
                        {translate("agentServiceTab.handoffTitle")}
                    </h3>
                    <p className="poph-svc__handoff-subtitle">
                        {translate("agentServiceTab.handoffSubtitle")}
                    </p>
                </div>
                <SofaSwitch
                    className="poph-svc__switch"
                    label={translate("agentServiceTab.handoffSwitch")}
                    checked={draft.humanHandoff}
                    onChange={(event) => onChange({ humanHandoff: event.target.checked })}
                />
            </div>

            {off && (
                <p className="poph-svc__handoff-note" role="status">
                    {translate("agentServiceTab.handoffOffHint")}
                </p>
            )}

            <div className="poph-svc__handoff-columns">
                <div className="poph-svc__handoff-sectors">
                    <SofaField
                        label={translate("agentServiceTab.defaultDepartmentLabel")}
                        hint={translate("agentServiceTab.defaultDepartmentHint")}
                        required
                        htmlFor="poph-svc-setor-padrao"
                    >
                        {(control) => (
                            <SofaSelect
                                id={control.id}
                                required={control.required}
                                aria-describedby={control.describedBy}
                                value={draft.defaultDepartment ?? ""}
                                onChange={(event) =>
                                    onChange({ defaultDepartment: event.target.value || null })
                                }
                            >
                                <option value="">
                                    {translate("agentServiceTab.chooseDepartment")}
                                </option>
                                {options.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {option.label}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>

                    <SofaField
                        label={translate("agentServiceTab.handoffDepartmentLabel")}
                        hint={translate("agentServiceTab.handoffDepartmentHint")}
                        error={errors["handoffDepartment"]}
                        htmlFor="poph-svc-setor-destino"
                    >
                        {(control) => (
                            <SofaSelect
                                id={control.id}
                                aria-describedby={control.describedBy}
                                invalid={control.invalid}
                                disabled={off}
                                value={draft.handoffDepartment ?? ""}
                                onChange={(event) =>
                                    onChange({ handoffDepartment: event.target.value || null })
                                }
                            >
                                <option value="">
                                    {translate("agentServiceTab.chooseDepartment")}
                                </option>
                                {options.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {option.label}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>

                    {departments.length === 0 && (
                        <p className="poph-svc__handoff-empty">
                            <span>{translate("agentServiceTab.noDepartmentsBody")}</span>
                            <SofaButton variant="subtle" size="sm" onClick={onCreateDepartment}>
                                {translate("agentServiceTab.createDepartment")}
                            </SofaButton>
                        </p>
                    )}
                </div>

                <div className="poph-svc__handoff-reasons">
                    <span className="poph-svc__reasons-label">
                        {translate("agentServiceTab.reasonsLabel")}
                    </span>

                    {off ? (
                        <p className="poph-svc__reasons-note">
                            {translate("agentServiceTab.reasonsDisabledHint")}
                        </p>
                    ) : (
                        <>
                            {entries.length === 0 ? (
                                <p className="poph-svc__reasons-note">
                                    {translate("agentServiceTab.reasonsEmpty")}
                                </p>
                            ) : (
                                <ul className="poph-svc__reasons">
                                    {entries.map((entry) => (
                                        <li key={`${entry.text}-${entry.index}`} className="poph-svc__reason">
                                            <span className="poph-svc__reason-text">{entry.text}</span>
                                            <SofaIconButton
                                                size={24}
                                                className="poph-svc__reason-remove"
                                                label={translate("agentServiceTab.removeReason", {
                                                    reason: entry.text,
                                                })}
                                                onClick={() => removeReason(entry.index)}
                                            >
                                                <IconClose size={15} aria-hidden="true" />
                                            </SofaIconButton>
                                        </li>
                                    ))}
                                </ul>
                            )}

                            <div className="poph-svc__reason-add">
                                <SofaInput
                                    aria-label={translate("agentServiceTab.addReason")}
                                    placeholder={translate("agentServiceTab.reasonPlaceholder")}
                                    value={reason}
                                    maxLength={LIMIT_REASON}
                                    disabled={full}
                                    autoComplete="off"
                                    onChange={(event) => {
                                        setReason(event.target.value);
                                        setReasonError("");
                                    }}
                                    onKeyDown={(event) => {
                                        if (event.key === "Enter") {
                                            event.preventDefault();
                                            addReason();
                                        }
                                    }}
                                />
                                <SofaButton
                                    variant="secondary"
                                    icon={<IconPlus size={14} aria-hidden="true" />}
                                    disabled={full}
                                    onClick={addReason}
                                >
                                    {translate("agentServiceTab.addReason")}
                                </SofaButton>
                            </div>

                            {(reasonError !== "" || full || errors["reasons"]) && (
                                <p className="poph-svc__reasons-error" role="alert">
                                    {reasonError !== ""
                                        ? reasonError
                                        : full
                                          ? translate("agentServiceTab.reasonsFull", {
                                                limit: LIMIT_REASONS,
                                            })
                                          : errors["reasons"]}
                                </p>
                            )}
                        </>
                    )}
                </div>
            </div>
        </SofaCard>
    );
}
