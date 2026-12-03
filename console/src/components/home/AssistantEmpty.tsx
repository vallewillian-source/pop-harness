import { useNavigate } from "react-router-dom";
import { SofaButton, SofaCard, SofaEmptyState, SofaTag } from "@sofacoding/sofa-ui";
import { IconBotOutline } from "../shell/icons";
import { useI18n } from "../../i18n";

export type AssistantEmptyProps = {
    orgId: string;
};

export function AssistantEmpty({ orgId }: AssistantEmptyProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    return (
        <SofaCard padding="none" className="poph-hm-assistant-empty">
            <SofaEmptyState
                className="poph-hm-empty-state"
                icon={<IconBotOutline size={22} />}
                title={translate("home.emptyAssistantsTitle")}
                description={translate("home.emptyAssistantsBody")}
                action={
                    <>
                        <SofaButton
                            variant="primary"
                            className="poph-hm-empty-state__action"
                            onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/agents`)}
                        >
                            {translate("home.emptyAssistantsAction")}
                        </SofaButton>
                        <SofaTag tier="quiet" className="poph-hm-empty-state__tag">
                            {translate("home.templateClinic")}
                        </SofaTag>
                        <SofaTag tier="quiet" className="poph-hm-empty-state__tag">
                            {translate("home.templateStore")}
                        </SofaTag>
                        <SofaTag tier="quiet" className="poph-hm-empty-state__tag">
                            {translate("home.templateServices")}
                        </SofaTag>
                    </>
                }
            />
        </SofaCard>
    );
}
