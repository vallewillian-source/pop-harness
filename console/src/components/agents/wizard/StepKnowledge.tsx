import {
    IconDatabase,
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaEmptyState,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { KnowledgeGroup } from "../../../api/knowledge";
import { useI18n } from "../../../i18n";

export type StepKnowledgeProps = {
    groups: KnowledgeGroup[];
    counts: Record<string, number | null>;
    selected: string[];
    loading: boolean;
    error: boolean;
    onRetry: () => void;
    onToggle: (id: string) => void;
};

export function StepKnowledge({
    groups,
    counts,
    selected,
    loading,
    error,
    onRetry,
    onToggle,
}: StepKnowledgeProps) {
    const { translate: t } = useI18n();

    function metaOf(group: KnowledgeGroup): string {
        const passages = counts[group.id];
        const chunks =
            passages === undefined || passages === null
                ? null
                : passages === 1
                  ? t("agentWizard.groupChunksOne")
                  : t("agentWizard.groupChunksMany", { count: passages });
        const users = group.agents?.length ?? 0;
        const usage =
            users === 0
                ? t("agentWizard.groupInLibrary")
                : users === 1
                  ? t("agentWizard.groupUsedByOne")
                  : t("agentWizard.groupUsedByMany", { count: users });
        return chunks === null
            ? usage
            : `${chunks}${t("agentWizard.dotJoin")}${usage}`;
    }

    return (
        <div className="poph-wz-step poph-wz-step--knowledge">
            <h2 className="poph-wz-card__title">{t("agentWizard.step3Title")}</h2>
            <p className="poph-wz-card__subtitle">{t("agentWizard.step3Subtitle")}</p>

            {loading ? (
                <div className="poph-wz-groups" aria-busy="true">
                    <span className="poph-wz-visually-hidden">{t("agentWizard.groupsLoading")}</span>
                    <SofaSkeleton height={64} radius="10px" />
                    <SofaSkeleton height={64} radius="10px" />
                    <SofaSkeleton height={64} radius="10px" />
                </div>
            ) : error ? (
                <SofaBanner
                    tone="danger"
                    title={t("agentWizard.groupsError")}
                    action={
                        <SofaButton variant="subtle" size="sm" onClick={onRetry}>
                            {t("agentWizard.retry")}
                        </SofaButton>
                    }
                />
            ) : groups.length === 0 ? (
                <SofaEmptyState
                    icon={<IconDatabase size={18} />}
                    title={t("agentWizard.groupsEmpty")}
                    description={t("agentWizard.groupsEmptyHint")}
                />
            ) : (
                <ul className="poph-wz-groups">
                    {groups.map((group) => {
                        const active = selected.includes(group.id);
                        const linked = (group.agents?.length ?? 0) > 0;
                        return (
                            <li
                                key={group.id}
                                className={
                                    active
                                        ? "poph-wz-group poph-wz-group--selected"
                                        : "poph-wz-group"
                                }
                            >
                                <SofaCheckbox
                                    className="poph-wz-group__check"
                                    label={group.name}
                                    description={metaOf(group)}
                                    checked={active}
                                    onChange={() => onToggle(group.id)}
                                />
                                <SofaTag tier={linked ? "strong" : "quiet"}>
                                    {linked
                                        ? t("agentWizard.groupTagLinked")
                                        : t("agentWizard.groupTagOptional")}
                                </SofaTag>
                            </li>
                        );
                    })}
                </ul>
            )}

            <SofaBanner tone="info" title={t("agentWizard.teachLaterTitle")}>
                <span className="poph-wz-banner__body">
                    {t("agentWizard.teachLaterBody")}
                </span>
            </SofaBanner>
        </div>
    );
}
