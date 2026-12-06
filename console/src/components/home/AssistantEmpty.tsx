import { useNavigate } from "react-router-dom";
import { IconPlus, SofaButton, SofaEmptyState } from "@sofacoding/sofa-ui";
import { IconBotOutline } from "../shell/icons";
import { useI18n } from "../../i18n";

export type AssistantEmptyProps = {
    orgId: string;
};

export function AssistantEmpty({ orgId }: AssistantEmptyProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    return (
        <SofaEmptyState
            className="poph-hm-assistant-slot poph-hm-assistant-empty"
            icon={<IconBotOutline size={18} />}
            title={translate("home.emptyAssistantsTitle")}
            action={
                <SofaButton
                    variant="secondary"
                    className="poph-hm-assistant-slot__action"
                    onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/agents`)}
                >
                    {translate("home.emptyAssistantsAction")}
                </SofaButton>
            }
        />
    );
}

export function AssistantAddCard({ orgId }: AssistantEmptyProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    return (
        <SofaEmptyState
            className="poph-hm-assistant-slot poph-hm-assistant-add"
            icon={<IconPlus size={16} />}
            title={translate("home.assistantAddTitle")}
            action={
                <SofaButton
                    variant="secondary"
                    className="poph-hm-assistant-slot__action"
                    onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/agents`)}
                >
                    {translate("home.assistantAddAction")}
                </SofaButton>
            }
        />
    );
}
