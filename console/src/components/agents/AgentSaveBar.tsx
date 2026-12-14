import { SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export type AgentSaveBarProps = {
    dirty: boolean;
    saving?: boolean;
    onSave: () => void;
    onDiscard: () => void;
    className?: string;
    savedText?: string;
    compactClean?: boolean;
};

export function AgentSaveBar({
    dirty,
    saving = false,
    onSave,
    onDiscard,
    className,
    savedText,
    compactClean = false,
}: AgentSaveBarProps) {
    const { translate } = useI18n();
    const barClassName = [
        "poph-ag-save",
        compactClean && !dirty ? "poph-ag-save--quiet" : null,
        className,
    ]
        .filter(Boolean)
        .join(" ");
    return (
        <div className={barClassName}>
            <span className="poph-ag-save__state">
                <span
                    className={
                        dirty
                            ? "poph-ag-save__dot poph-ag-save__dot--dirty"
                            : "poph-ag-save__dot poph-ag-save__dot--saved"
                    }
                    aria-hidden="true"
                />
                <span className="poph-ag-save__text">
                    {dirty
                        ? translate("agentHeader.saveDirty")
                        : (savedText ?? translate("agentHeader.saveSaved"))}
                </span>
            </span>
            <span className="poph-ag-save__actions">
                <SofaButton
                    variant="secondary"
                    size="sm"
                    className="poph-ag-save__button"
                    disabled={!dirty || saving}
                    onClick={onDiscard}
                >
                    {translate("agentHeader.saveDiscard")}
                </SofaButton>
                <SofaButton
                    variant="primary"
                    size="sm"
                    className="poph-ag-save__button poph-ag-save__button--primary"
                    loading={saving}
                    disabled={!dirty || saving}
                    onClick={onSave}
                >
                    {translate("agentHeader.saveSubmit")}
                </SofaButton>
            </span>
        </div>
    );
}
