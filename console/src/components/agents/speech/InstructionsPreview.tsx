import { useId, useState } from "react";
import { IconRefresh, SofaCard, SofaIconButton } from "@sofacoding/sofa-ui";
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
    const bodyId = useId();
    const [expanded, setExpanded] = useState(false);
    const empty = markdown.trim() === "";

    return (
        <SofaCard padding="none" className="poph-sp__preview">
            <div className="poph-sp__preview-head">
                <h2 className="poph-sp__preview-title">{translate("agentSpeech.previewTitle")}</h2>
                <SofaIconButton
                    label={translate("agentSpeech.refreshPreview")}
                    size={28}
                    loading={refreshing}
                    onClick={onRefresh}
                    className="poph-sp__refresh"
                >
                    <IconRefresh size={14} aria-hidden="true" />
                </SofaIconButton>
            </div>
            {error !== null && (
                <p className="poph-sp__preview-error" role="alert">
                    {translate("agentSpeech.previewError", { message: error })}
                </p>
            )}
            <div
                id={bodyId}
                className={
                    expanded
                        ? "poph-sp__preview-body poph-sp__preview-body--expanded"
                        : "poph-sp__preview-body poph-sp__preview-body--collapsed"
                }
            >
                {empty ? (
                    <p className="poph-sp__preview-empty">
                        {translate("agentSpeech.previewEmpty")}
                    </p>
                ) : (
                    <MarkdownView markdown={markdown} />
                )}
            </div>
            <div className="poph-sp__preview-foot">
                <span className="poph-sp__preview-saved">
                    {translate("agentSpeech.previewSaved")}
                </span>
                {!empty && (
                    <button
                        type="button"
                        className="poph-sp__link poph-sp__preview-toggle"
                        aria-expanded={expanded}
                        aria-controls={bodyId}
                        onClick={() => setExpanded((current) => !current)}
                    >
                        {translate(
                            expanded ? "agentSpeech.previewCollapse" : "agentSpeech.previewExpand",
                        )}
                    </button>
                )}
            </div>
        </SofaCard>
    );
}
