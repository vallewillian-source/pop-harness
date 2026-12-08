import { IconPlus, SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { PageHeader, PageHeaderButtonLabel } from "../../../ui/PageHeader";

export type AgentsPageHeaderProps = {
    total: number;
    onNew: () => void;
    canCreate?: boolean;
};

export function AgentsPageHeader({ total, onNew, canCreate = true }: AgentsPageHeaderProps) {
    const { translate } = useI18n();

    return (
        <PageHeader
            title={translate("shell.navAssistants")}
            count={total}
            countLabel={translate(
                total === 1 ? "assistantsScreen.headerCountOne" : "assistantsScreen.headerCountMany",
                { count: total },
            )}
            actions={
                canCreate ? (
                    <SofaButton
                        variant="primary"
                        icon={<IconPlus size={14} aria-hidden="true" />}
                        onClick={onNew}
                    >
                        <PageHeaderButtonLabel
                            label={translate("assistantsScreen.newAgent")}
                            short={translate("assistantsScreen.newAgentShort")}
                        />
                    </SofaButton>
                ) : undefined
            }
        />
    );
}
