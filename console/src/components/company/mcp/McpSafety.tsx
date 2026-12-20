import { SofaRadio } from "@sofacoding/sofa-ui";
import {
    EXTERNAL_ACTION_POLICIES,
    type ExternalActionPolicy,
    type McpSettings,
} from "../../../api/mcp";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";
import { formatNumber } from "../../../i18n/format";

export type McpSafetyProps = {
    settings: McpSettings;
    policy: ExternalActionPolicy;
    onPolicyChange: (policy: ExternalActionPolicy) => void;
    readOnly: boolean;
};

const POLICY_LABEL: Record<ExternalActionPolicy, TranslationKey> = {
    confirm_when_supported: "company.mcpPolicyConfirmSupported",
    always_confirm: "company.mcpPolicyAlwaysConfirm",
    off: "company.mcpPolicyOff",
};

const POLICY_DESCRIPTION: Record<ExternalActionPolicy, TranslationKey> = {
    confirm_when_supported: "company.mcpPolicyConfirmSupportedDesc",
    always_confirm: "company.mcpPolicyAlwaysConfirmDesc",
    off: "company.mcpPolicyOffDesc",
};

export function uploadLimitLabel(bytes: number): string {
    if (bytes >= 1024 * 1024) {
        const megabytes = bytes / (1024 * 1024);
        const rounded = Number.isInteger(megabytes) ? String(megabytes) : megabytes.toFixed(1);
        return `${rounded} MB`;
    }
    if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${bytes} B`;
}

export function McpSafety({ settings, policy, onPolicyChange, readOnly }: McpSafetyProps) {
    const { translate: t } = useI18n();
    const limits = settings.limits;

    return (
        <section className="poph-co-panel poph-mcp-panel" aria-labelledby="poph-mcp-safety">
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-safety" className="poph-co-panel__title">
                        {t("company.mcpSafetyTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpSafetyBody")}
                    </p>
                </div>
            </div>

            <fieldset className="poph-mcp-policy">
                <legend className="poph-mcp-policy__legend">
                    {t("company.mcpPolicyLabel")}
                </legend>
                <div className="poph-mcp-policy__options">
                    {EXTERNAL_ACTION_POLICIES.map((value) => (
                        <SofaRadio
                            key={value}
                            name="poph-mcp-external-policy"
                            value={value}
                            label={t(POLICY_LABEL[value])}
                            description={t(POLICY_DESCRIPTION[value])}
                            checked={policy === value}
                            disabled={readOnly}
                            onChange={() => onPolicyChange(value)}
                        />
                    ))}
                </div>
            </fieldset>

            <dl className="poph-mcp-facts poph-mcp-facts--limits">
                <div className="poph-mcp-facts__heading">
                    <dt>{t("company.mcpRateLimitsTitle")}</dt>
                    <dd className="poph-co-muted">{t("company.mcpRateLimitsBody")}</dd>
                </div>
                <div>
                    <dt>{t("company.mcpRateLimitCalls")}</dt>
                    <dd className="poph-mcp-mono">{formatNumber(limits.rate_per_minute)}</dd>
                </div>
                <div>
                    <dt>{t("company.mcpRateLimitWrites")}</dt>
                    <dd className="poph-mcp-mono">{formatNumber(limits.write_rate_per_minute)}</dd>
                </div>
                <div>
                    <dt>{t("company.mcpRateLimitUpload")}</dt>
                    <dd className="poph-mcp-mono">{uploadLimitLabel(limits.max_upload_bytes)}</dd>
                </div>
            </dl>
        </section>
    );
}
