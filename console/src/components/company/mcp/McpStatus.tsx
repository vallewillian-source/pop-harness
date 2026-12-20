import {
    IconCopy,
    SofaButton,
    SofaStatusIndicator,
    SofaSwitch,
    SofaTag,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import type { McpSettings } from "../../../api/mcp";
import { useI18n } from "../../../i18n";
import type { McpCopyHandler } from "./mcpSnippets";

export type McpStatusProps = {
    settings: McpSettings;
    enabled: boolean;
    onEnabledChange: (value: boolean) => void;
    onCopy: McpCopyHandler;
    readOnly: boolean;
};

function statusOf(settings: McpSettings): {
    tone: SofaStatusTone;
    labelKey:
        | "company.mcpStatusEnabled"
        | "company.mcpStatusDisabled"
        | "company.mcpStatusInstanceDisabled";
} {
    if (!settings.instance_enabled) {
        return { tone: "danger", labelKey: "company.mcpStatusInstanceDisabled" };
    }
    if (settings.enabled) {
        return { tone: "success", labelKey: "company.mcpStatusEnabled" };
    }
    return { tone: "muted", labelKey: "company.mcpStatusDisabled" };
}

export function McpStatus({
    settings,
    enabled,
    onEnabledChange,
    onCopy,
    readOnly,
}: McpStatusProps) {
    const { translate: t } = useI18n();
    const status = statusOf(settings);

    return (
        <section className="poph-co-panel poph-mcp-panel" aria-labelledby="poph-mcp-status">
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-status" className="poph-co-panel__title">
                        {t("company.mcpStatusTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpStatusBody")}
                    </p>
                </div>
                <SofaStatusIndicator tone={status.tone}>
                    {t(status.labelKey)}
                </SofaStatusIndicator>
            </div>

            <SofaSwitch
                label={t("company.mcpEnableLabel")}
                description={t("company.mcpEnableHint")}
                checked={enabled}
                disabled={readOnly || !settings.instance_enabled}
                onChange={(event) => onEnabledChange(event.target.checked)}
            />

            <dl className="poph-mcp-facts">
                <div>
                    <dt>{t("company.mcpEndpointLabel")}</dt>
                    <dd className="poph-mcp-endpoint">
                        <code className="poph-mcp-code">{settings.endpoint_url}</code>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            icon={<IconCopy size={14} aria-hidden="true" />}
                            onClick={() =>
                                onCopy(settings.endpoint_url, "company.mcpEndpointCopied")
                            }
                        >
                            {t("company.mcpCopyEndpoint")}
                        </SofaButton>
                    </dd>
                </div>
                <div>
                    <dt>{t("company.mcpProtocolVersions")}</dt>
                    <dd className="poph-mcp-facts__tags">
                        {settings.protocol_versions.map((version) => (
                            <SofaTag key={version} tier="quiet">
                                {version}
                            </SofaTag>
                        ))}
                    </dd>
                </div>
                <div>
                    <dt>{t("company.mcpServerVersion")}</dt>
                    <dd className="poph-mcp-mono">{settings.server_version}</dd>
                </div>
            </dl>
        </section>
    );
}
