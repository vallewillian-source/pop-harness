import { useEffect, useState } from "react";
import {
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaInput,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconGlobe } from "../shell/icons";

export type SiteLinkDrawerProps = {
    open: boolean;
    onClose: () => void;
    onUploadInstead: () => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function SiteLinkDrawer({
    open,
    onClose,
    onUploadInstead,
}: SiteLinkDrawerProps) {
    const { translate: t } = useI18n();
    const [url, setUrl] = useState("");

    useEffect(() => {
        if (open) setUrl("");
    }, [open]);

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next) onClose();
            }}
            title={t("library.siteTitle")}
            description={t("library.siteDescription")}
            closeLabel={t("library.siteClose")}
            size="lg"
            className="poph-klib-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" onClick={onClose}>
                        {t("library.siteClose")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        icon={<IconUpload size={14} aria-hidden="true" />}
                        onClick={onUploadInstead}
                    >
                        {t("library.emptyUpload")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-klib-site">
                <SofaBanner
                    tone="warn"
                    title={t("library.siteUnavailableTitle")}
                >
                    {t("library.siteUnavailableBody")}
                </SofaBanner>

                <div className="poph-klib-site__row">
                    <SofaField
                        label={t("library.siteUrl")}
                        hint={t("library.siteUnavailableTitle")}
                        htmlFor="poph-klib-site-url"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={url}
                                placeholder={t("agentKnowledgeTab.siteUrlPlaceholder")}
                                onChange={(event) => setUrl(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaButton
                        variant="secondary"
                        disabled
                        icon={<IconGlobe size={14} aria-hidden="true" />}
                    >
                        {t("library.siteRead")}
                    </SofaButton>
                </div>

                <SofaBanner tone="info" title={t("library.sitePublic")} />
            </div>
        </SofaDrawer>
    );
}
