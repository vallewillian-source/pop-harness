import { IconTrash, SofaButton, SofaIconButton, SofaStatusIndicator } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type ChatHeaderProps = {
    title: string;
};

export function ChatHeader({ title }: ChatHeaderProps) {
    const { translate } = useI18n();
    return (
        <div className="poph-tst__chat-head">
            <div className="poph-tst__chat-title">
                <span className="poph-tst__chat-name">{title}</span>
                <SofaStatusIndicator tone="info" className="poph-tst__sandbox">
                    {translate("agentTestTab.sandbox")}
                </SofaStatusIndicator>
            </div>
            <div className="poph-tst__chat-actions">
                <span
                    className="poph-tst__chat-action"
                    title={translate("agentTestTab.renameUnavailable")}
                >
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        disabled
                        aria-describedby="poph-tst-sem-renomear"
                    >
                        {translate("agentTestTab.rename")}
                    </SofaButton>
                </span>
                <span
                    className="poph-tst__chat-action"
                    title={translate("agentTestTab.deleteUnavailable")}
                >
                    <SofaIconButton
                        size={32}
                        disabled
                        label={translate("agentTestTab.deleteConversation")}
                        aria-describedby="poph-tst-sem-excluir"
                    >
                        <IconTrash size={15} aria-hidden="true" />
                    </SofaIconButton>
                </span>
                <span id="poph-tst-sem-renomear" className="poph-tst__sr">
                    {translate("agentTestTab.renameUnavailable")}
                </span>
                <span id="poph-tst-sem-excluir" className="poph-tst__sr">
                    {translate("agentTestTab.deleteUnavailable")}
                </span>
            </div>
        </div>
    );
}
