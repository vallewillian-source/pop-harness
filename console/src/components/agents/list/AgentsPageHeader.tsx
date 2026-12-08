import { IconPlus, SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type AgentsPageHeaderProps = {
    total: number;
    onNew: () => void;
    canCreate?: boolean;
};

export function AgentsPageHeader({ total, onNew, canCreate = true }: AgentsPageHeaderProps) {
    const { translate } = useI18n();
    const newLabel = translate("assistantsScreen.newAgent");

    return (
        <header className="poph-al-head">
            <div className="poph-al-head__titleline">
                <h1 className="poph-al-head__title">
                    {translate("assistantsScreen.pageTitle")}
                </h1>
                {total > 0 && (
                    <span className="poph-al-head__count">
                        <span aria-hidden="true">{total}</span>
                        <span className="poph-al-sr">
                            {translate(
                                total === 1
                                    ? "assistantsScreen.headerCountOne"
                                    : "assistantsScreen.headerCountMany",
                                { count: total },
                            )}
                        </span>
                    </span>
                )}
            </div>
            {canCreate && (
                <SofaButton
                    variant="primary"
                    className="poph-al-head__new"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                    aria-label={newLabel}
                    onClick={onNew}
                >
                    <span className="poph-al-head__new-full">{newLabel}</span>
                    <span className="poph-al-head__new-short" aria-hidden="true">
                        {translate("assistantsScreen.newAgentShort")}
                    </span>
                </SofaButton>
            )}
        </header>
    );
}
