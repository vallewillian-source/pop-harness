import { SofaField, SofaSelect, SofaTextarea } from "@sofacoding/sofa-ui";
import { IDIOMAS } from "../../../api/instructions";
import { useI18n } from "../../../i18n";
import { TEMPLATES, TONES } from "./templates";
import type { TemplateId, WizardDraft } from "./wizardTypes";

export type StepSpeechProps = {
    draft: WizardDraft;
    onPatch: (patch: Partial<WizardDraft>) => void;
    onTemplate: (id: TemplateId) => void;
};

export function StepSpeech({ draft, onPatch, onTemplate }: StepSpeechProps) {
    const { translate: t } = useI18n();

    return (
        <div className="poph-wz-step poph-wz-step--speech">
            <h2 className="poph-wz-card__title">{t("agentWizard.step2Title")}</h2>

            <div className="poph-wz-field-block">
                <span className="poph-wz-legend" id="poph-wz-templates-label">
                    {t("agentWizard.templatesLabel")}
                </span>
                <div
                    className="poph-wz-templates"
                    role="group"
                    aria-labelledby="poph-wz-templates-label"
                >
                    {TEMPLATES.map((template) => (
                        <button
                            key={template.id}
                            type="button"
                            className={
                                draft.template === template.id
                                    ? "poph-wz-tpl poph-wz-tpl--selected"
                                    : "poph-wz-tpl"
                            }
                            aria-pressed={draft.template === template.id}
                            onClick={() => onTemplate(template.id)}
                        >
                            <span className="poph-wz-tpl__name">{t(template.nameKey)}</span>
                            <span className="poph-wz-tpl__hint">{t(template.hintKey)}</span>
                        </button>
                    ))}
                </div>
            </div>

            <div className="poph-wz-tone-row">
                <div className="poph-wz-tone">
                    <span className="poph-wz-legend" id="poph-wz-tone-label">
                        {t("agentWizard.toneLabel")}
                    </span>
                    <div
                        className="poph-wz-tone__options"
                        role="radiogroup"
                        aria-labelledby="poph-wz-tone-label"
                    >
                        {TONES.map((tone) => {
                            const active = draft.tone === tone.id;
                            return (
                                <label
                                    key={tone.id}
                                    className={
                                        active
                                            ? "poph-wz-tone__chip poph-wz-tone__chip--selected"
                                            : "poph-wz-tone__chip"
                                    }
                                >
                                    <input
                                        type="radio"
                                        name="poph-wz-tone"
                                        className="sofa-radio__input"
                                        value={tone.id}
                                        checked={active}
                                        onChange={() => onPatch({ tone: tone.id })}
                                    />
                                    <span>{t(tone.labelKey)}</span>
                                </label>
                            );
                        })}
                    </div>
                </div>

                <SofaField label={t("agentWizard.languageLabel")} className="poph-wz-language">
                    {({ id, describedBy, invalid, required }) => (
                        <SofaSelect
                            id={id}
                            value={draft.language}
                            aria-describedby={describedBy}
                            invalid={invalid}
                            required={required}
                            onChange={(event) => onPatch({ language: event.target.value })}
                        >
                            {IDIOMAS.map((language) => (
                                <option key={language.value} value={language.value}>
                                    {t(language.labelKey)}
                                </option>
                            ))}
                        </SofaSelect>
                    )}
                </SofaField>
            </div>

            <div className="poph-wz-two">
                <SofaField label={t("agentWizard.doesLabel")}>
                    {({ id, describedBy, invalid, required }) => (
                        <SofaTextarea
                            id={id}
                            className="poph-wz-textarea"
                            value={draft.does}
                            rows={3}
                            placeholder={t("agentWizard.doesPlaceholder")}
                            aria-describedby={describedBy}
                            invalid={invalid}
                            required={required}
                            onChange={(event) => onPatch({ does: event.target.value })}
                        />
                    )}
                </SofaField>
                <SofaField label={t("agentWizard.doesNotLabel")}>
                    {({ id, describedBy, invalid, required }) => (
                        <SofaTextarea
                            id={id}
                            className="poph-wz-textarea"
                            value={draft.doesNot}
                            rows={3}
                            placeholder={t("agentWizard.doesNotPlaceholder")}
                            aria-describedby={describedBy}
                            invalid={invalid}
                            required={required}
                            onChange={(event) => onPatch({ doesNot: event.target.value })}
                        />
                    )}
                </SofaField>
            </div>
        </div>
    );
}
