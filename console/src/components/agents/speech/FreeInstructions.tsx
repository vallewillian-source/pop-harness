import { SofaCard, SofaField, SofaTag, SofaTextarea } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type FreeInstructionsProps = {
    markdown: string;
    disabled: boolean;
    onChange: (markdown: string) => void;
};

export function FreeInstructions({ markdown, disabled, onChange }: FreeInstructionsProps) {
    const { translate } = useI18n();
    return (
        <SofaCard padding="none" className="poph-sp__editor">
            <div className="poph-sp__editor-head">
                <h2 className="poph-sp__card-title">{translate("agentSpeech.editorTitle")}</h2>
                <SofaTag tier="strong">{translate("agentSpeech.sourceOfTruthTag")}</SofaTag>
            </div>
            <SofaField
                label={translate("agentSpeech.editorFieldLabel")}
                htmlFor="poph-sp-markdown"
            >
                {({ id, describedBy, invalid, required }) => (
                    <SofaTextarea
                        id={id}
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        resize="none"
                        spellCheck={false}
                        disabled={disabled}
                        className="poph-sp__editor-input"
                        value={markdown}
                        onChange={(event) => onChange(event.target.value)}
                    />
                )}
            </SofaField>
        </SofaCard>
    );
}
