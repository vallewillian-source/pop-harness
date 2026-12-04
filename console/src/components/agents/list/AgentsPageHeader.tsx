import { IconPlus, SofaButton, SofaCountChip } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type AgentsPageHeaderProps = {
    orgName: string;
    total: number;
    onNew: () => void;
    canCreate?: boolean;
};

export function AgentsPageHeader({ orgName, total, onNew, canCreate = true }: AgentsPageHeaderProps) {
    const { translate } = useI18n();

    return (
        <header className="poph-al-head">
            <div className="poph-al-head__texts">
                <p className="poph-al-head__eyebrow">
                    {translate("assistantsScreen.eyebrow", { org: orgName })}
                </p>
                <div className="poph-al-head__titleline">
                    <h1 className="poph-al-head__title">
                        {translate("assistantsScreen.pageTitle")}
                    </h1>
                    {total > 0 && (
                        <SofaCountChip className="poph-al-head__count">{total}</SofaCountChip>
                    )}
                </div>
                <p className="poph-al-head__description">
                    {translate("assistantsScreen.pageDescription")}
                </p>
            </div>
            {canCreate && (
                <SofaButton
                    variant="primary"
                    className="poph-al-head__new"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                    onClick={onNew}
                >
                    {translate("assistantsScreen.newAgent")}
                </SofaButton>
            )}
        </header>
    );
}
