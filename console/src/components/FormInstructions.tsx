
import {
    IconPlus,
    IconTrash,
    SofaButton,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaSwitch,
    SofaTag,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import {
    CONTINGENCY_ACTIONS,
    EMOJIS,
    ESTILOS,
    TOOLS,
    FORMATS,
    IDIOMAS,
    TOOL_NAMES,
    type Structured,
} from "../api/instructions";
import { SectionAgent } from "../components/TabsAgent";
import { useI18n } from "../i18n";

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type ErrorsForm = {
    name?: string;
    principles?: string;
    tools?: string;
};

export type FormInstructionsProps = {
    value: Structured;
    onChange: (fresh: Structured) => void;
    errors: ErrorsForm;
    disabled?: boolean;
};

export function FormInstructions({
    value,
    onChange,
    errors,
    disabled = false,
}: FormInstructionsProps) {
    const { translate: t } = useI18n();
    const identity = value.identity;
    const tone = value.tone;
    const scope = value.scope;

    function changeIdentity(field: keyof Structured["identity"], text: string) {
        onChange({ ...value, identity: { ...identity, [field]: text } });
    }

    function changeTone(field: keyof Structured["tone"], text: string) {
        onChange({ ...value, tone: { ...tone, [field]: text } });
    }

    function changeScope(field: "does" | "does_not", text: string) {
        onChange({ ...value, scope: { ...scope, [field]: text } });
    }

    function changePrinciple(index: number, change: Partial<Structured["principles"][number]>) {
        const principles = value.principles.map((principle, position) =>
            position === index ? { ...principle, ...change } : principle,
        );
        onChange({ ...value, principles });
    }

    function removePrinciple(index: number) {
        onChange({
            ...value,
            principles: value.principles.filter((_, position) => position !== index),
        });
    }

    function addPrinciple() {
        onChange({
            ...value,
            principles: [...value.principles, { rule: "", fallback_action: "say_dont_know" }],
        });
    }

    function changeTool(
        index: number,
        change: Partial<Structured["tools"][number]>,
    ) {
        const tools = value.tools.map((tool, position) =>
            position === index ? { ...tool, ...change } : tool,
        );
        onChange({ ...value, tools });
    }

    function toggleTool(name: string, linked: boolean) {
        const index = value.tools.findIndex((tool) => tool.name === name);
        if (index >= 0) {
            changeTool(index, { enabled: linked });
            return;
        }
        onChange({
            ...value,
            tools: [...value.tools, { name: name, enabled: linked, when_to_use: "" }],
        });
    }

    const toolByName = new Map(value.tools.map((tool, index) => [tool.name, index]));
    const unknown = value.tools.filter(
        (tool) => !TOOL_NAMES.includes(tool.name),
    );

    return (
        <div className="poph-instructions__form">
            <SectionAgent
                title={t("instructions.sectionIdentity")}
                description={t("instructions.sectionIdentityDescription")}
            >
                <div className="poph-stack">
                <div className="poph-grid">
                    <SofaField
                        label={t("instructions.nameLabel")}
                        hint={t("instructions.nameHint")}
                        error={errors.name}
                        required
                        htmlFor="poph-inst-nome"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={identity.name}
                                autoComplete="off"
                                disabled={disabled}
                                onChange={(event) => changeIdentity("name", event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField label={t("instructions.roleLabel")} hint={t("instructions.roleHint")}>
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={identity.role}
                                autoComplete="off"
                                disabled={disabled}
                                onChange={(event) => changeIdentity("role", event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField label={t("instructions.companyLabel")} hint={t("instructions.companyHint")}>
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={identity.company}
                                autoComplete="off"
                                disabled={disabled}
                                onChange={(event) => changeIdentity("company", event.target.value)}
                            />
                        )}
                    </SofaField>
                </div>
                <SofaField
                    label={t("instructions.companyDescriptionLabel")}
                    hint={t("instructions.companyDescriptionHint")}
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={identity.company_description}
                            rows={3}
                            disabled={disabled}
                            onChange={(event) =>
                                changeIdentity("company_description", event.target.value)
                            }
                        />
                    )}
                </SofaField>
                </div>
            </SectionAgent>

            <SectionAgent
                title={t("instructions.sectionPrinciples")}
                description={t("instructions.sectionPrinciplesDescription")}
            >
                {errors.principles && (
                    <p role="alert" className="poph-section-error">
                        {errors.principles}
                    </p>
                )}
                {value.principles.length === 0 ? (
                    <p className="poph-mono-muted">{t("instructions.noPrinciples")}</p>
                ) : (
                    <ol className="poph-list-principles">
                        {value.principles.map((principle, index) => (
                            <li className="poph-principle" key={`principio-${index}`}>
                                <SofaField
                                    label={t("instructions.ruleLabel", { number: index + 1 })}
                                    error={
                                        errors.principles && !principle.rule.trim()
                                            ? t("instructions.emptyRuleError")
                                            : undefined
                                    }
                                >
                                    {(control) => (
                                        <SofaInput
                                            {...withoutDescribedBy(control)}
                                            value={principle.rule}
                                            autoComplete="off"
                                            disabled={disabled}
                                            onChange={(event) =>
                                                changePrinciple(index, { rule: event.target.value })
                                            }
                                        />
                                    )}
                                </SofaField>
                                <SofaField label={t("instructions.fallbackLabel")}>
                                    {(control) => (
                                        <SofaSelect
                                            {...withoutDescribedBy(control)}
                                            value={principle.fallback_action}
                                            disabled={disabled}
                                            onChange={(event) =>
                                                changePrinciple(index, {
                                                    fallback_action: event.target.value,
                                                })
                                            }
                                        >
                                            {CONTINGENCY_ACTIONS.map((action) => (
                                                <option key={action.value} value={action.value}>
                                                    {t(action.labelKey)}
                                                </option>
                                            ))}
                                        </SofaSelect>
                                    )}
                                </SofaField>
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    icon={<IconTrash aria-hidden="true" />}
                                    disabled={disabled}
                                    aria-label={t("instructions.removeRuleLabel", { number: index + 1 })}
                                    onClick={() => removePrinciple(index)}
                                >
                                    {t("instructions.remove")}
                                </SofaButton>
                            </li>
                        ))}
                    </ol>
                )}
                <div>
                    <SofaButton
                        variant="secondary"
                        icon={<IconPlus aria-hidden="true" />}
                        disabled={disabled}
                        onClick={addPrinciple}
                    >
                        {t("instructions.addPrinciple")}
                    </SofaButton>
                </div>
            </SectionAgent>

            <SectionAgent
                title={t("instructions.sectionScope")}
                description={t("instructions.sectionScopeDescription")}
            >
                <SofaField label={t("instructions.doesLabel")}>
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={scope.does}
                            rows={3}
                            disabled={disabled}
                            onChange={(event) => changeScope("does", event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaField label={t("instructions.doesNotLabel")}>
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={scope.does_not}
                            rows={3}
                            disabled={disabled}
                            onChange={(event) => changeScope("does_not", event.target.value)}
                        />
                    )}
                </SofaField>
            </SectionAgent>

            <SectionAgent
                title={t("instructions.sectionTone")}
                description={t("instructions.sectionToneDescription")}
            >
                <div className="poph-grid">
                    <SofaField label={t("instructions.languageLabel")}>
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={tone.language}
                                disabled={disabled}
                                onChange={(event) => changeTone("language", event.target.value)}
                            >
                                {IDIOMAS.map((idioma) => (
                                    <option key={idioma.value} value={idioma.value}>
                                        {t(idioma.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    <SofaField label={t("instructions.styleLabel")}>
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={tone.style}
                                disabled={disabled}
                                onChange={(event) => changeTone("style", event.target.value)}
                            >
                                {ESTILOS.map((estilo) => (
                                    <option key={estilo.value} value={estilo.value}>
                                        {t(estilo.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    <SofaField label={t("instructions.emojiLabel")}>
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={tone.emoji_policy}
                                disabled={disabled}
                                onChange={(event) => changeTone("emoji_policy", event.target.value)}
                            >
                                {EMOJIS.map((emoji) => (
                                    <option key={emoji.value} value={emoji.value}>
                                        {t(emoji.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    <SofaField label={t("instructions.formatLabel")}>
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={tone.format}
                                disabled={disabled}
                                onChange={(event) => changeTone("format", event.target.value)}
                            >
                                {FORMATS.map((format) => (
                                    <option key={format.value} value={format.value}>
                                        {t(format.labelKey)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                </div>
                <SofaField
                    label={t("instructions.extraRestrictionsLabel")}
                    hint={t("instructions.extraRestrictionsHint")}
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={tone.extra_restrictions}
                            autoComplete="off"
                            disabled={disabled}
                            onChange={(event) =>
                                changeTone("extra_restrictions", event.target.value)
                            }
                        />
                    )}
                </SofaField>
            </SectionAgent>

            <SectionAgent
                title={t("instructions.sectionTools")}
                description={t("instructions.sectionToolsDescription")}
            >
                {errors.tools && (
                    <p role="alert" className="poph-section-error">
                        {errors.tools}
                    </p>
                )}
                <div className="poph-list-tools">
                    {TOOLS.map((tool) => {
                        const index = toolByName.get(tool.name);
                        const current = index === undefined ? undefined : value.tools[index];
                        const linked = current?.enabled ?? false;
                        return (
                            <div className="poph-tool" key={tool.name}>
                                <SofaSwitch
                                    label={t(tool.labelKey)}
                                    description={`${t(tool.descriptionKey)} (${tool.name})`}
                                    checked={linked}
                                    disabled={disabled}
                                    onChange={(event) =>
                                        toggleTool(tool.name, event.target.checked)
                                    }
                                />
                                {linked && (
                                    <SofaField
                                        label={t("instructions.whenToUseLabel", { tool: t(tool.labelKey).toLowerCase() })}
                                        hint={t("instructions.whenToUseHint")}
                                    >
                                        {(control) => (
                                            <SofaInput
                                                {...withoutDescribedBy(control)}
                                                value={current?.when_to_use ?? ""}
                                                autoComplete="off"
                                                disabled={disabled}
                                                onChange={(event) =>
                                                    index === undefined
                                                        ? undefined
                                                        : changeTool(index, {
                                                              when_to_use: event.target.value,
                                                          })
                                                }
                                            />
                                        )}
                                    </SofaField>
                                )}
                            </div>
                        );
                    })}
                </div>
                {unknown.length > 0 && (
                    <div className="poph-stack" style={{ gap: 6 }}>
                        <p className="poph-section-error">{t("instructions.unknownToolsWarning")}</p>
                        {unknown.map((tool) => (
                            <div className="poph-tool" key={tool.name}>
                                <SofaTag tier="strong">{t("instructions.toolOutsideV1", { name: tool.name })}</SofaTag>
                                <SofaSwitch
                                    label={t("instructions.keepToolLabel", { name: tool.name })}
                                    description={t("instructions.keepToolDescription")}
                                    checked={tool.enabled}
                                    disabled={disabled}
                                    onChange={(event) => {
                                        const position = value.tools.findIndex(
                                            (item) => item.name === tool.name,
                                        );
                                        if (position >= 0) {
                                            changeTool(position, {
                                                enabled: event.target.checked,
                                            });
                                        }
                                    }}
                                />
                            </div>
                        ))}
                    </div>
                )}
            </SectionAgent>

            <SectionAgent
                title={t("instructions.sectionExtra")}
                description={t("instructions.sectionExtraDescription")}
            >
                <SofaField label={t("instructions.extraLabel")}>
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={value.extra_instructions}
                            rows={4}
                            disabled={disabled}
                            onChange={(event) =>
                                onChange({ ...value, extra_instructions: event.target.value })
                            }
                        />
                    )}
                </SofaField>
            </SectionAgent>
        </div>
    );
}
