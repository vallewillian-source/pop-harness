import { SofaBanner, SofaCard } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { initialsOf } from "./wizardTypes";

export type WizardSummaryProps = {
    name: string;
    role: string;
    photo: string | null;
    department: string;
    tone: string;
    language: string;
    knowledge: string;
};

function SummaryRow({ label, value }: { label: string; value: string }) {
    return (
        <div className="poph-wz-summary__row">
            <dt className="poph-wz-summary__label">{label}</dt>
            <dd className="poph-wz-summary__value" title={value}>
                {value}
            </dd>
        </div>
    );
}

export function WizardSummary({
    name,
    role,
    photo,
    department,
    tone,
    language,
    knowledge,
}: WizardSummaryProps) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="none" className="poph-wz-summary">
            <div className="poph-wz-summary__body">
                <p className="poph-wz-summary__title">{t("agentWizard.summaryTitle")}</p>
                <div className="poph-wz-summary__identity">
                    <span className="poph-wz-avatar" aria-hidden="true">
                        {photo === null ? (
                            <span className="poph-wz-avatar__inner">{initialsOf(name)}</span>
                        ) : (
                            <img className="poph-wz-avatar__photo" src={photo} alt="" />
                        )}
                    </span>
                    <span className="poph-wz-summary__texts">
                        <span className="poph-wz-summary__name">{name}</span>
                        <span className="poph-wz-summary__role">{role}</span>
                    </span>
                </div>
                <span className="poph-wz-summary__divider" aria-hidden="true" />
                <dl className="poph-wz-summary__rows">
                    <SummaryRow
                        label={t("agentWizard.summaryDepartment")}
                        value={department}
                    />
                    <SummaryRow label={t("agentWizard.summaryTone")} value={tone} />
                    <SummaryRow label={t("agentWizard.summaryLanguage")} value={language} />
                    <SummaryRow label={t("agentWizard.summaryKnowledge")} value={knowledge} />
                </dl>
                <SofaBanner tone="info" title={t("agentWizard.readyTitle")}>
                    <span className="poph-wz-banner__body">{t("agentWizard.readyBody")}</span>
                </SofaBanner>
            </div>
        </SofaCard>
    );
}
