import { IconPlus, SofaButton, SofaCountChip } from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";

export type TeamHeaderProps = {
    orgName: string;
    total: number;
    onNew: () => void;
};

export function TeamHeader({ orgName, total, onNew }: TeamHeaderProps) {
    const { translate: t } = useI18n();

    useAffordance({
        id: "team.invite",
        kind: "button",
        label: t("team.newDepartment"),
        onClick: onNew,
    });

    return (
        <header className="poph-team-head">
            <div className="poph-team-head__top">
                <div className="poph-team-head__texts">
                    <p className="poph-team-head__eyebrow">
                        {orgName === ""
                            ? t("team.eyebrowFallback")
                            : t("team.eyebrowOrg", { org: orgName })}
                    </p>
                    <div className="poph-team-head__titleline">
                        <h1 className="poph-team-head__title">{t("team.pageTitle")}</h1>
                        {total > 0 && (
                            <SofaCountChip className="poph-team-head__count">
                                {total}
                            </SofaCountChip>
                        )}
                    </div>
                    <p className="poph-team-head__description">
                        {t("team.pageDescription")}
                    </p>
                </div>
                <div className="poph-team-head__actions">
                    <SofaButton
                        variant="primary"
                        className="poph-team-head__new"
                        icon={<IconPlus size={14} aria-hidden="true" />}
                        onClick={onNew}
                    >
                        {t("team.newDepartment")}
                    </SofaButton>
                </div>
            </div>
        </header>
    );
}
