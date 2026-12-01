import { SofaBanner, SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type FreeModeBannerProps = {
    savedAsFreeText: boolean;
    disabled: boolean;
    onConvert: () => void;
};

export function FreeModeBanner({ savedAsFreeText, disabled, onConvert }: FreeModeBannerProps) {
    const { translate } = useI18n();
    return (
        <SofaBanner
            tone="info"
            className="poph-sp__banner"
            title={translate(
                savedAsFreeText ? "agentSpeech.freeBannerTitle" : "agentSpeech.freeDraftTitle",
            )}
            action={
                <SofaButton variant="secondary" size="sm" disabled={disabled} onClick={onConvert}>
                    {translate("agentSpeech.convertToGuided")}
                </SofaButton>
            }
        >
            <span className="poph-sp__banner-body">
                {translate("agentSpeech.freeBannerBody")}
            </span>
        </SofaBanner>
    );
}
