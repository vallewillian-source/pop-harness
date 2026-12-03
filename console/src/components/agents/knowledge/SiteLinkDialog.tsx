import { useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type SiteLinkDialogProps = {
    open: boolean;
    onClose: () => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function SiteLinkDialog({ open, onClose }: SiteLinkDialogProps) {
    const { translate: t } = useI18n();
    const [url, setUrl] = useState("");

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next) onClose();
            }}
            title={t("agentKnowledgeTab.siteTitle")}
            closeLabel={t("agentKnowledgeTab.siteClose")}
            size="sm"
            id="poph-link-site"
            footer={
                <SofaButton variant="secondary" onClick={onClose}>
                    {t("agentKnowledgeTab.siteClose")}
                </SofaButton>
            }
        >
            <div className="poph-knw__form">
                <SofaBanner tone="warn" title={t("agentKnowledgeTab.siteUnavailable")}>
                    {t("agentKnowledgeTab.siteBody")}
                </SofaBanner>
                <SofaField
                    label={t("agentKnowledgeTab.siteUrl")}
                    hint={t("agentKnowledgeTab.siteUnavailable")}
                    htmlFor="poph-link-site-url"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={url}
                            disabled
                            readOnly
                            placeholder={t("agentKnowledgeTab.siteUrlPlaceholder")}
                            onChange={(event) => setUrl(event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaButton variant="primary" disabled fullWidth>
                    {t("agentKnowledgeTab.siteImport")}
                </SofaButton>
            </div>
        </SofaModal>
    );
}
