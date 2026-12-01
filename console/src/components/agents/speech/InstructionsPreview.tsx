import {
    IconRefresh,
    SofaButton,
    SofaCard,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { MarkdownView } from "./MarkdownView";

export type InstructionsPreviewProps = {
    markdown: string;
    refreshing: boolean;
    error: string | null;
    onRefresh: () => void;
};

export function InstructionsPreview({
    markdown,
    refreshing,
    error,
    onRefresh,
}: InstructionsPreviewProps) {
    const { translate } = useI18n();
    return (
        <SofaCard padding="none" className="poph-sp__preview">
            <div className="poph-sp__preview-head">
                <h2 className="poph-sp__card-title">{translate("agentSpeech.previewTitle")}</h2>
                <SofaButton
                    variant="subtle"
                    size="sm"
                    icon={<IconRefresh size={14} aria-hidden="true" />}
                    loading={refreshing}
                    onClick={onRefresh}
                    className="poph-sp__refresh"
                >
                    {translate("agentSpeech.refreshPreview")}
                </SofaButton>
            </div>
            {error !== null && (
                <p className="poph-sp__preview-error" role="alert">
                    {translate("agentSpeech.previewError", { message: error })}
                </p>
            )}
            <div className="poph-sp__preview-body">
                {markdown.trim() === "" ? (
                    <p className="poph-sp__preview-empty">
                        {translate("agentSpeech.previewEmpty")}
                    </p>
                ) : (
                    <MarkdownView markdown={markdown} />
                )}
            </div>
            <div className="poph-sp__preview-foot">
                <SofaStatusIndicator tone="info">
                    {translate("agentSpeech.previewSaved")}
                </SofaStatusIndicator>
            </div>
        </SofaCard>
    );
}
