import { useNavigate } from "react-router-dom";
import { IconPlus } from "@sofacoding/sofa-ui";
import { IconBotOutline } from "../shell/icons";
import { useI18n } from "../../i18n";

export type AssistantEmptyProps = {
    orgId: string;
    canWrite?: boolean;
};

export function AssistantEmpty({ orgId, canWrite = false }: AssistantEmptyProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    return (
        <button
            type="button"
            className="poph-hm-assistant-slot poph-hm-assistant-empty"
            onClick={() =>
                navigate(
                    `/orgs/${encodeURIComponent(orgId)}${canWrite ? "/agents/new" : "/agents"}`,
                )
            }
        >
            <span className="poph-hm-assistant-slot__icon">
                <IconBotOutline size={18} />
            </span>
            <span className="poph-hm-assistant-slot__title">
                {translate("home.emptyAssistantsTitle")}
            </span>
            <span className="poph-hm-assistant-slot__action">
                {translate("home.emptyAssistantsAction")}
            </span>
        </button>
    );
}

export function AssistantAddCard({ orgId }: AssistantEmptyProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    return (
        <button
            type="button"
            className="poph-hm-assistant-slot poph-hm-assistant-add"
            onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/agents`)}
        >
            <span className="poph-hm-assistant-slot__icon">
                <IconPlus size={16} />
            </span>
            <span className="poph-hm-assistant-slot__title">
                {translate("home.assistantAddTitle")}
            </span>
            <span className="poph-hm-assistant-slot__action">
                {translate("home.assistantAddAction")}
            </span>
        </button>
    );
}
