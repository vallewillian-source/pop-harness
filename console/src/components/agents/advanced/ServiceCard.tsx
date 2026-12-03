import { SofaCard, SofaField, SofaInput } from "@sofacoding/sofa-ui";
import type { ModelField, TextModel } from "../../../api/modelJev";
import { useI18n } from "../../../i18n";

export type ServiceCardProps = {
    value: TextModel;
    errors: Partial<Record<ModelField, string>>;
    disabled: boolean;
    onChange: (field: ModelField, value: string) => void;
};

export function ServiceCard({ value, errors, disabled, onChange }: ServiceCardProps) {
    const { translate } = useI18n();

    function numberField(
        field: ModelField,
        label: string,
        id: string,
        mode: "decimal" | "numeric" = "numeric",
    ) {
        return (
            <SofaField label={label} error={errors[field]} htmlFor={id}>
                {({ id: controlId, describedBy, invalid, required }) => (
                    <SofaInput
                        id={controlId}
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        className="poph-av__mono"
                        inputMode={mode}
                        autoComplete="off"
                        disabled={disabled}
                        value={value[field]}
                        onChange={(event) => onChange(field, event.target.value)}
                    />
                )}
            </SofaField>
        );
    }

    return (
        <SofaCard padding="none" className="poph-av__card">
            <h2 className="poph-av__card-title">
                {translate("agentAdvancedTab.serviceTitle")}
            </h2>
            <div className="poph-av__row poph-av__row--three">
                {numberField(
                    "grouping_window_ms",
                    translate("agentAdvancedTab.fieldGrouping"),
                    "poph-av-grouping",
                )}
                {numberField(
                    "max_tool_rounds",
                    translate("agentAdvancedTab.fieldRounds"),
                    "poph-av-rounds",
                )}
                {numberField(
                    "max_tool_calls",
                    translate("agentAdvancedTab.fieldCalls"),
                    "poph-av-calls",
                )}
            </div>
            <div className="poph-av__row poph-av__row--pair">
                {numberField(
                    "rag_top_k",
                    translate("agentAdvancedTab.fieldTopK"),
                    "poph-av-top-k",
                )}
                {numberField(
                    "rag_min_score",
                    translate("agentAdvancedTab.fieldCut"),
                    "poph-av-cut",
                    "decimal",
                )}
            </div>
        </SofaCard>
    );
}
