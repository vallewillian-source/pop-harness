import { useState } from "react";
import { SofaCard, SofaField, SofaInput, SofaSelect } from "@sofacoding/sofa-ui";
import type { ModelField, TextModel } from "../../../api/modelJev";
import { useI18n } from "../../../i18n";

export type ModelOption = { key: string; provider: string; model: string };

export type ModelCardProps = {
    value: TextModel;
    options: ModelOption[];
    defaultModel: string | null;
    defaultProvider: string | null;
    errors: Partial<Record<ModelField, string>>;
    disabled: boolean;
    onChange: (field: ModelField, value: string) => void;
};

const CUSTOM = "__custom__";

function pairKey(provider: string, model: string): string {
    return `${provider}\u0000${model}`;
}

export function ModelCard({
    value,
    options,
    defaultModel,
    defaultProvider,
    errors,
    disabled,
    onChange,
}: ModelCardProps) {
    const { translate } = useI18n();
    const [forceCustom, setForceCustom] = useState(false);

    const currentKey = pairKey(value.provider.trim(), value.model.trim());
    const inherits = value.provider.trim() === "" && value.model.trim() === "";
    const known = options.some((option) => option.key === currentKey);
    const customVisible = forceCustom || (!inherits && !known);
    const selectValue = customVisible ? CUSTOM : inherits ? "" : currentKey;

    const inheritLabel =
        defaultModel === null
            ? translate("agentAdvancedTab.inheritPlain")
            : translate("agentAdvancedTab.inheritDefault", { model: defaultModel });

    function chooseModel(next: string) {
        if (next === "") {
            setForceCustom(false);
            onChange("provider", "");
            onChange("model", "");
            return;
        }
        if (next === CUSTOM) {
            setForceCustom(true);
            if (value.provider.trim() === "" && value.model.trim() === "") {
                const seed = options[0];
                if (seed !== undefined) {
                    onChange("provider", seed.provider);
                    onChange("model", seed.model);
                }
            }
            return;
        }
        const picked = options.find((option) => option.key === next);
        if (picked === undefined) return;
        setForceCustom(false);
        onChange("provider", picked.provider);
        onChange("model", picked.model);
    }

    function textField(
        field: ModelField,
        label: string,
        id: string,
        placeholder?: string,
        mode?: "decimal" | "numeric",
    ) {
        return (
            <SofaField
                label={label}
                error={errors[field]}
                htmlFor={id}
            >
                {({ id: controlId, describedBy, invalid, required }) => (
                    <SofaInput
                        id={controlId}
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        className="poph-av__mono"
                        autoComplete="off"
                        inputMode={mode}
                        placeholder={placeholder}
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
            <div className="poph-av__card-head">
                <h2 className="poph-av__card-title">
                    {translate("agentAdvancedTab.modelTitle")}
                </h2>
                <span className="poph-av__provider">
                    {value.provider.trim() !== ""
                        ? translate("agentAdvancedTab.providerDefault", {
                              provider: value.provider.trim(),
                          })
                        : defaultProvider !== null
                          ? translate("agentAdvancedTab.providerDefault", {
                                provider: defaultProvider,
                            })
                          : translate("agentAdvancedTab.providerInherited")}
                </span>
            </div>
            <div className="poph-av__row poph-av__row--model">
                <SofaField
                    label={translate("agentAdvancedTab.fieldModel")}
                    htmlFor="poph-av-model"
                >
                    {({ id, describedBy, invalid, required }) => (
                        <SofaSelect
                            id={id}
                            aria-describedby={describedBy}
                            invalid={invalid}
                            required={required}
                            disabled={disabled}
                            value={selectValue}
                            onChange={(event) => chooseModel(event.target.value)}
                        >
                            <option value="">{inheritLabel}</option>
                            {options.map((option) => (
                                <option key={option.key} value={option.key}>
                                    {option.provider.trim() === ""
                                        ? option.model
                                        : translate("agentAdvancedTab.modelOption", {
                                              model: option.model,
                                              provider: option.provider,
                                          })}
                                </option>
                            ))}
                            <option value={CUSTOM}>
                                {translate("agentAdvancedTab.customModel")}
                            </option>
                        </SofaSelect>
                    )}
                </SofaField>
                {textField(
                    "temperature",
                    translate("agentAdvancedTab.fieldTemperature"),
                    "poph-av-temperature",
                    undefined,
                    "decimal",
                )}
            </div>
            {customVisible && (
                <div className="poph-av__row poph-av__row--pair">
                    <SofaField
                        label={translate("agentAdvancedTab.fieldProvider")}
                        error={errors.provider}
                        htmlFor="poph-av-provider"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaInput
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                autoComplete="off"
                                disabled={disabled}
                                value={value.provider}
                                onChange={(event) => onChange("provider", event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={translate("agentAdvancedTab.fieldModel")}
                        error={errors.model}
                        htmlFor="poph-av-model-name"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaInput
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                autoComplete="off"
                                disabled={disabled}
                                value={value.model}
                                onChange={(event) => onChange("model", event.target.value)}
                            />
                        )}
                    </SofaField>
                </div>
            )}
            <div className="poph-av__row poph-av__row--pair">
                {textField(
                    "max_output_tokens",
                    translate("agentAdvancedTab.fieldMaxOutput"),
                    "poph-av-max-output",
                    undefined,
                    "numeric",
                )}
                {textField(
                    "max_context_tokens",
                    translate("agentAdvancedTab.fieldMaxContext"),
                    "poph-av-max-context",
                    undefined,
                    "numeric",
                )}
            </div>
        </SofaCard>
    );
}
