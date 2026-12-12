import { SofaBanner, SofaCheckbox } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { SearchNotReadyBanner } from "../../SearchNotReadyBanner";
import type { WizardDraft } from "./wizardTypes";

export type ReviewGroup = {
    name: string;
    count: number | null;
};

export type StepReviewProps = {
    draft: WizardDraft;
    departmentName: string;
    languageLabel: string;
    templateLabel: string | null;
    toneLabel: string | null;
    groups: ReviewGroup[];
    aiConnected: boolean | null;
    searchReady?: boolean | null;
    onToggleOpenTest: (value: boolean) => void;
};

function ReviewRow({ label, value }: { label: string; value: string }) {
    return (
        <div className="poph-wz-review__row">
            <dt className="poph-wz-review__label">{label}</dt>
            <dd className="poph-wz-review__value" title={value}>
                {value}
            </dd>
        </div>
    );
}

export function StepReview({
    draft,
    departmentName,
    languageLabel,
    templateLabel,
    toneLabel,
    groups,
    aiConnected,
    searchReady,
    onToggleOpenTest,
}: StepReviewProps) {
    const { translate: t } = useI18n();
    const dot = t("agentWizard.dotJoin");

    const knowledge =
        groups.length === 0
            ? t("agentWizard.reviewKnowledgeNone")
            : groups
                  .map((group) =>
                      group.count === null
                          ? group.name
                          : t("agentWizard.reviewKnowledgeItem", {
                                name: group.name,
                                count: group.count,
                            }),
                  )
                  .join(t("agentWizard.pluralJoin"));

    const personality = [templateLabel, toneLabel, t("agentWizard.reviewLanguage", { language: languageLabel })]
        .filter((part): part is string => part !== null && part.length > 0)
        .join(dot);

    const identity =
        draft.role.trim() === ""
            ? draft.name
            : `${draft.name}${dot}${draft.role}`;

    return (
        <div className="poph-wz-step poph-wz-step--review">
            <h2 className="poph-wz-card__title">{t("agentWizard.step4Title")}</h2>
            <p className="poph-wz-card__subtitle">{t("agentWizard.step4Subtitle")}</p>

            <SearchNotReadyBanner ready={searchReady ?? null} />

            <dl className="poph-wz-review">
                <ReviewRow label={t("agentWizard.reviewAgent")} value={identity} />
                <ReviewRow label={t("agentWizard.summaryDepartment")} value={departmentName} />
                <ReviewRow label={t("agentWizard.reviewPersonality")} value={personality} />
                <ReviewRow label={t("agentWizard.reviewKnowledge")} value={knowledge} />
                <ReviewRow
                    label={t("agentWizard.reviewTools")}
                    value={t("agentWizard.reviewToolsValue")}
                />
            </dl>

            <SofaCheckbox
                className="poph-wz-check"
                label={t("agentWizard.reviewOpenTest")}
                description={t("agentWizard.reviewOpenTestHint")}
                checked={draft.openTest}
                onChange={(event) => onToggleOpenTest(event.target.checked)}
            />

            {aiConnected === null ? null : aiConnected ? (
                <SofaBanner tone="success" title={t("agentWizard.aiReadyTitle")}>
                    <span className="poph-wz-banner__body">{t("agentWizard.aiReadyBody")}</span>
                </SofaBanner>
            ) : (
                <SofaBanner tone="warn" title={t("agentWizard.aiMissingTitle")}>
                    <span className="poph-wz-banner__body">{t("agentWizard.aiMissingBody")}</span>
                </SofaBanner>
            )}
        </div>
    );
}
