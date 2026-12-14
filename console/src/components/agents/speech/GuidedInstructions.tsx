import {
    IconClose,
    SofaCard,
    SofaField,
    SofaIconButton,
    SofaInput,
    SofaSelect,
    SofaSwitch,
    SofaTextarea,
} from "@sofacoding/sofa-ui";
import {
    EMOJIS,
    ESTILOS,
    FORMATS,
    IDIOMAS,
    TOOLS,
    type Principle,
    type Structured,
} from "../../../api/instructions";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

export type GuidedErrors = {
    name?: string;
    principles?: string;
    tools?: string;
};

export type GuidedInstructionsProps = {
    value: Structured;
    errors: GuidedErrors;
    disabled: boolean;
    advanced: boolean;
    onChange: (next: Structured) => void;
};

const PRIMARY_TOOLS: ReadonlyArray<{ name: string; labelKey: TranslationKey }> = [
    { name: "consultar_base", labelKey: "agentSpeech.toolConsult" },
    { name: "buscar_produto", labelKey: "agentSpeech.toolCatalog" },
    { name: "enviar_arquivo", labelKey: "agentSpeech.toolFiles" },
    { name: "transferir", labelKey: "agentSpeech.toolHandoff" },
];

const CART_TOOLS = TOOLS.filter((tool) => tool.name.startsWith("cart_"));

function toolEnabled(value: Structured, name: string): boolean {
    return value.tools.some((tool) => tool.name === name && tool.enabled);
}

function toggleTool(value: Structured, name: string, enabled: boolean): Structured {
    const exists = value.tools.some((tool) => tool.name === name);
    const tools = exists
        ? value.tools.map((tool) => (tool.name === name ? { ...tool, enabled } : tool))
        : [...value.tools, { name, enabled, when_to_use: "" }];
    return { ...value, tools };
}

export function GuidedInstructions({
    value,
    errors,
    disabled,
    advanced,
    onChange,
}: GuidedInstructionsProps) {
    const { translate } = useI18n();

    return (
        <>
            <SofaCard padding="none" className="poph-sp__card">
                <h2 className="poph-sp__card-title">{translate("agentSpeech.identityTitle")}</h2>
                <div className="poph-sp__row poph-sp__row--identity">
                    <SofaField
                        label={translate("agentSpeech.nameLabel")}
                        error={errors.name}
                        required
                        htmlFor="poph-sp-name"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaInput
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                autoComplete="off"
                                disabled={disabled}
                                value={value.identity.name}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        identity: { ...value.identity, name: event.target.value },
                                    })
                                }
                            />
                        )}
                    </SofaField>
                    <SofaField label={translate("agentSpeech.roleLabel")} htmlFor="poph-sp-role">
                        {({ id, describedBy, invalid, required }) => (
                            <SofaInput
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                autoComplete="off"
                                disabled={disabled}
                                value={value.identity.role}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        identity: { ...value.identity, role: event.target.value },
                                    })
                                }
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={translate("agentSpeech.languageLabel")}
                        htmlFor="poph-sp-language"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaSelect
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                disabled={disabled}
                                value={value.tone.language}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        tone: { ...value.tone, language: event.target.value },
                                    })
                                }
                            >
                                {IDIOMAS.map((item) => (
                                    <option key={item.value} value={item.value}>
                                        {translate(item.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                </div>
                <div className="poph-sp__row poph-sp__row--identity">
                    <SofaField label={translate("agentSpeech.styleLabel")} htmlFor="poph-sp-style">
                        {({ id, describedBy, invalid, required }) => (
                            <SofaSelect
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                disabled={disabled}
                                value={value.tone.style}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        tone: { ...value.tone, style: event.target.value },
                                    })
                                }
                            >
                                {ESTILOS.map((item) => (
                                    <option key={item.value} value={item.value}>
                                        {translate(item.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    <SofaField label={translate("agentSpeech.emojiLabel")} htmlFor="poph-sp-emoji">
                        {({ id, describedBy, invalid, required }) => (
                            <SofaSelect
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                disabled={disabled}
                                value={value.tone.emoji_policy}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        tone: { ...value.tone, emoji_policy: event.target.value },
                                    })
                                }
                            >
                                {EMOJIS.map((item) => (
                                    <option key={item.value} value={item.value}>
                                        {translate(item.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    <SofaField label={translate("agentSpeech.formatLabel")} htmlFor="poph-sp-format">
                        {({ id, describedBy, invalid, required }) => (
                            <SofaSelect
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                disabled={disabled}
                                value={value.tone.format}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        tone: { ...value.tone, format: event.target.value },
                                    })
                                }
                            >
                                {FORMATS.map((item) => (
                                    <option key={item.value} value={item.value}>
                                        {translate(item.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                </div>
            </SofaCard>

            <SofaCard padding="none" className="poph-sp__card">
                <h2 className="poph-sp__card-title">{translate("agentSpeech.scopeTitle")}</h2>
                <div className="poph-sp__row poph-sp__row--scope">
                    <SofaField
                        label={translate("agentSpeech.doesLabel")}
                        htmlFor="poph-sp-does"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaTextarea
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                resize="none"
                                disabled={disabled}
                                className="poph-sp__scope-text"
                                value={value.scope.does}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        scope: { ...value.scope, does: event.target.value },
                                    })
                                }
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={translate("agentSpeech.doesNotLabel")}
                        htmlFor="poph-sp-does-not"
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaTextarea
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                resize="none"
                                disabled={disabled}
                                className="poph-sp__scope-text"
                                value={value.scope.does_not}
                                onChange={(event) =>
                                    onChange({
                                        ...value,
                                        scope: { ...value.scope, does_not: event.target.value },
                                    })
                                }
                            />
                        )}
                    </SofaField>
                </div>
            </SofaCard>

            <SofaCard padding="none" className="poph-sp__card">
                <div className="poph-sp__card-head">
                    <h2 className="poph-sp__card-title">{translate("agentSpeech.rulesTitle")}</h2>
                    <button
                        type="button"
                        className="poph-sp__link poph-sp__add-rule"
                        disabled={disabled}
                        onClick={() =>
                            onChange({
                                ...value,
                                principles: [
                                    ...value.principles,
                                    { rule: "", fallback_action: "say_dont_know" },
                                ],
                            })
                        }
                    >
                        {translate("agentSpeech.addRule")}
                    </button>
                </div>
                {value.principles.length === 0 && (
                    <p className="poph-sp__empty">{translate("agentSpeech.rulesEmpty")}</p>
                )}
                {value.principles.length > 0 && (
                    <div className="poph-sp__rules-wrap">
                        <div className="poph-sp__rules-head" aria-hidden="true">
                            <span />
                            <span>{translate("agentSpeech.ruleColumn")}</span>
                            <span>{translate("agentSpeech.fallbackLabel")}</span>
                            <span />
                        </div>
                        <div className="poph-sp__rules">
                            {value.principles.map((principle, index) => (
                                <div className="poph-sp__rule" key={`rule-${index}`}>
                                    <span className="poph-sp__rule-index" aria-hidden="true">
                                        {String(index + 1).padStart(2, "0")}
                                    </span>
                                    <SofaField
                                        className="poph-sp__rule-field poph-sp__rule-field--rule"
                                        label={translate("agentSpeech.ruleLabel", {
                                            number: index + 1,
                                        })}
                                        error={
                                            principle.rule.trim() === ""
                                                ? translate(
                                                      "instructions.validationPrinciplesRequired",
                                                  )
                                                : undefined
                                        }
                                        htmlFor={`poph-sp-rule-${index}`}
                                    >
                                        {({ id, describedBy, invalid, required }) => (
                                            <SofaInput
                                                id={id}
                                                aria-describedby={describedBy}
                                                invalid={invalid}
                                                required={required}
                                                autoComplete="off"
                                                disabled={disabled}
                                                value={principle.rule}
                                                onChange={(event) => {
                                                    const principles: Principle[] =
                                                        value.principles.map((item, itemIndex) =>
                                                            itemIndex === index
                                                                ? {
                                                                      ...item,
                                                                      rule: event.target.value,
                                                                  }
                                                                : item,
                                                        );
                                                    onChange({ ...value, principles });
                                                }}
                                            />
                                        )}
                                    </SofaField>
                                    <SofaField
                                        className="poph-sp__rule-field poph-sp__rule-field--fallback"
                                        label={translate("agentSpeech.fallbackLabel")}
                                        htmlFor={`poph-sp-fallback-${index}`}
                                    >
                                        {({ id, describedBy, invalid, required }) => (
                                            <SofaSelect
                                                id={id}
                                                aria-describedby={describedBy}
                                                invalid={invalid}
                                                required={required}
                                                disabled={disabled}
                                                value={principle.fallback_action}
                                                onChange={(event) => {
                                                    const principles: Principle[] =
                                                        value.principles.map((item, itemIndex) =>
                                                            itemIndex === index
                                                                ? {
                                                                      ...item,
                                                                      fallback_action:
                                                                          event.target.value,
                                                                  }
                                                                : item,
                                                        );
                                                    onChange({ ...value, principles });
                                                }}
                                            >
                                                <option value="say_dont_know">
                                                    {translate("instructions.fallbackSayDontKnow")}
                                                </option>
                                                <option value="transfer">
                                                    {translate("instructions.fallbackTransfer")}
                                                </option>
                                                <option value="escalate">
                                                    {translate("instructions.fallbackEscalate")}
                                                </option>
                                            </SofaSelect>
                                        )}
                                    </SofaField>
                                    <SofaIconButton
                                        label={translate("agentSpeech.removeRule", {
                                            number: index + 1,
                                        })}
                                        size={28}
                                        disabled={disabled}
                                        className="poph-sp__rule-remove"
                                        onClick={() =>
                                            onChange({
                                                ...value,
                                                principles: value.principles.filter(
                                                    (_item, itemIndex) => itemIndex !== index,
                                                ),
                                            })
                                        }
                                    >
                                        <IconClose size={14} aria-hidden="true" />
                                    </SofaIconButton>
                                </div>
                            ))}
                        </div>
                    </div>
                )}
                {errors.principles !== undefined && (
                    <p className="poph-sp__field-error" role="alert">
                        {errors.principles}
                    </p>
                )}
            </SofaCard>

            <SofaCard padding="none" className="poph-sp__card">
                <h2 className="poph-sp__card-title">{translate("agentSpeech.toolsTitle")}</h2>
                <div className="poph-sp__switch-grid">
                    {PRIMARY_TOOLS.map((tool) => (
                        <SofaSwitch
                            key={tool.name}
                            label={translate(tool.labelKey)}
                            disabled={disabled}
                            checked={toolEnabled(value, tool.name)}
                            onChange={(event) =>
                                onChange(toggleTool(value, tool.name, event.target.checked))
                            }
                        />
                    ))}
                </div>
                {advanced && (
                    <div className="poph-sp__cart">
                        <span className="poph-sp__cart-label">
                            {translate("agentSpeech.cartToolsLabel")}
                        </span>
                        <div className="poph-sp__cart-chips">
                            {CART_TOOLS.map((tool) => {
                                const enabled = toolEnabled(value, tool.name);
                                return (
                                    <button
                                        key={tool.name}
                                        type="button"
                                        className="poph-sp__chip"
                                        aria-pressed={enabled}
                                        disabled={disabled}
                                        onClick={() =>
                                            onChange(toggleTool(value, tool.name, !enabled))
                                        }
                                    >
                                        {translate(tool.labelKey)}
                                    </button>
                                );
                            })}
                        </div>
                    </div>
                )}
                {errors.tools !== undefined && (
                    <p className="poph-sp__field-error" role="alert">
                        {errors.tools}
                    </p>
                )}
                {advanced && (
                    <SofaField label={translate("agentSpeech.extraLabel")} htmlFor="poph-sp-extra">
                        {({ id, describedBy, invalid, required }) => (
                            <SofaTextarea
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                resize="none"
                                disabled={disabled}
                                className="poph-sp__extra"
                                placeholder={translate("agentSpeech.extraHint")}
                                value={value.extra_instructions}
                                onChange={(event) =>
                                    onChange({ ...value, extra_instructions: event.target.value })
                                }
                            />
                        )}
                    </SofaField>
                )}
            </SofaCard>
        </>
    );
}
