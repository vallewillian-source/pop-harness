import { useEffect, useState } from "react";
import {
    IconCopy,
    IconExternalLink,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaSwitch,
} from "@sofacoding/sofa-ui";
import { updateOrgIntegration, type Integration } from "../../api/integrations";
import { useI18n } from "../../i18n";
import { siteHref, snippetFor } from "./EssentialChannels";
import type { SiteConnection } from "./channelData";

export type SiteDrawerProps = {
    open: boolean;
    orgId: string;
    site: SiteConnection;
    onOpenChange: (open: boolean) => void;
    onSaved: (integration: Integration) => void;
};

export function SiteDrawer({
    open,
    orgId,
    site,
    onOpenChange,
    onSaved,
}: SiteDrawerProps) {
    const { translate: t } = useI18n();
    const [active, setActive] = useState(true);
    const [saving, setSaving] = useState(false);
    const [notice, setNotice] = useState("");
    const [error, setError] = useState("");
    const [copied, setCopied] = useState(false);

    useEffect(() => {
        if (!open) return;
        setActive(site?.integration.status !== "inactive");
        setNotice("");
        setError("");
        setCopied(false);
    }, [open, site]);

    const url = site?.url ?? "";
    const snippet = site === null ? "" : snippetFor(url, site.agent?.slug ?? "");

    const save = async () => {
        if (site === null || saving) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const updated = await updateOrgIntegration(
                orgId,
                site.integration.id,
                site.integration.version,
                { status: active ? "active" : "inactive" },
            );
            setNotice(t("whatsapp.saved"));
            onSaved(updated);
        } catch (failure) {
            setError(
                failure instanceof Error && failure.message
                    ? failure.message
                    : t("whatsapp.saveError"),
            );
        } finally {
            setSaving(false);
        }
    };

    const copy = async () => {
        if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) return;
        try {
            await navigator.clipboard.writeText(snippet);
            setCopied(true);
        } catch {
            setCopied(false);
        }
    };

    return (
        <SofaDrawer
            open={open}
            onOpenChange={onOpenChange}
            title={t("channels.siteName")}
            description={t("channels.siteHint")}
            closeLabel={t("whatsapp.close")}
            size="lg"
            footer={
                <>
                    <SofaButton variant="subtle" onClick={() => onOpenChange(false)}>
                        {t("whatsapp.close")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={saving}
                        disabled={site === null}
                        onClick={() => void save()}
                    >
                        {t("channels.save")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-ch-drawer">
                {site === null ? (
                    <SofaBanner tone="info" title={t("channels.siteUnavailableHint")}>
                        {t("channels.siteUnavailableBody")}
                    </SofaBanner>
                ) : (
                    <>
                        {notice !== "" && <SofaBanner tone="success" title={notice} />}
                        {error !== "" && (
                            <SofaBanner tone="danger" title={t("whatsapp.saveError")}>
                                {error}
                            </SofaBanner>
                        )}
                        <SofaSwitch
                            label={t("channels.siteActive")}
                            description={t("channels.siteHint")}
                            checked={active}
                            onChange={(event) => setActive(event.target.checked)}
                        />
                        <SofaField
                            label={t("channels.assistantLabel")}
                            hint={t("whatsapp.moveAssistantHint")}
                            htmlFor="poph-ch-site-agent"
                        >
                            {(control) =>
                                site.agent !== null ? (
                                    <SofaSelect {...control} value={site.agent.id} disabled>
                                        <option value={site.agent.id}>{site.agent.name}</option>
                                    </SofaSelect>
                                ) : (
                                    <SofaSelect {...control} value="" disabled>
                                        <option value="">{t("whatsapp.noAssistantLinked")}</option>
                                    </SofaSelect>
                                )
                            }
                        </SofaField>
                        <div className="poph-ch-drawer__url">
                            <SofaField label={t("channels.siteAddress")} htmlFor="poph-ch-site-url">
                                {(control) => (
                                    <SofaInput
                                        {...control}
                                        value={url}
                                        readOnly
                                        className="poph-ch-mono"
                                    />
                                )}
                            </SofaField>
                            <SofaButton
                                variant="secondary"
                                icon={<IconExternalLink size={14} aria-hidden="true" />}
                                onClick={() => window.open(siteHref(url), "_blank", "noopener")}
                            >
                                {t("channels.openChatbot")}
                            </SofaButton>
                        </div>
                        <SofaCard padding="md" className="poph-ch-drawer__snippet">
                            <div className="poph-ch-drawer__snippet-head">
                                <h3 className="poph-ch-drawer__card-title">
                                    {t("channels.copyCode")}
                                </h3>
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    icon={<IconCopy size={14} aria-hidden="true" />}
                                    onClick={() => void copy()}
                                >
                                    {copied ? t("channels.copied") : t("channels.copyCode")}
                                </SofaButton>
                            </div>
                            <pre className="poph-ch-drawer__code">{snippet}</pre>
                        </SofaCard>
                        <SofaBanner tone="info" title={t("channels.siteEmbedHint")} />
                    </>
                )}
            </div>
        </SofaDrawer>
    );
}
