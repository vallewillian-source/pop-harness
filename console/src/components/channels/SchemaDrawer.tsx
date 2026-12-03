import { useEffect, useMemo, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaTextarea,
} from "@sofacoding/sofa-ui";
import { updateIntegration, type Integration } from "../../api/integrations";
import type { Agent } from "../../api/agents";
import { useI18n } from "../../i18n";

export type SchemaDrawerProps = {
    open: boolean;
    orgId: string;
    row: { integration: Integration; agent: Agent } | null;
    onOpenChange: (open: boolean) => void;
    onSaved: (integration: Integration) => void;
};

function pretty(value: unknown): string {
    if (value === undefined || value === null) return "{}";
    return JSON.stringify(value, null, 2);
}

function parseObject(text: string): Record<string, unknown> | null {
    const trimmed = text.trim();
    if (trimmed === "") return {};
    const value: unknown = JSON.parse(trimmed);
    if (typeof value !== "object" || value === null || Array.isArray(value)) {
        throw new Error("the value must be a JSON object");
    }
    return value as Record<string, unknown>;
}

export function SchemaDrawer({
    open,
    orgId,
    row,
    onOpenChange,
    onSaved,
}: SchemaDrawerProps) {
    const { translate: t } = useI18n();
    const [config, setConfig] = useState("{}");
    const [secrets, setSecrets] = useState("");
    const [saving, setSaving] = useState(false);
    const [error, setError] = useState("");
    const [notice, setNotice] = useState("");

    const integration = row?.integration ?? null;

    useEffect(() => {
        if (!open) return;
        setConfig(pretty(integration?.configuration));
        setSecrets("");
        setError("");
        setNotice("");
    }, [open, integration]);

    const title = useMemo(
        () => t("whatsapp.schemaTitle"),
        [t],
    );

    const save = async () => {
        if (integration === null || row === null || saving) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const configuration = parseObject(config);
            const secretValues: Record<string, string> = {};
            const parsedSecrets = parseObject(secrets);
            for (const [key, value] of Object.entries(parsedSecrets ?? {})) {
                if (typeof value !== "string") {
                    throw new Error(`secret "${key}" must be a string`);
                }
                secretValues[key] = value;
            }
            const updated = await updateIntegration(
                orgId,
                row.agent.id,
                integration.id,
                integration.version,
                {
                    configuration: configuration ?? {},
                    ...(Object.keys(secretValues).length > 0
                        ? { secrets: secretValues }
                        : {}),
                },
            );
            onSaved(updated);
            setNotice(t("whatsapp.schemaSaved"));
            onOpenChange(false);
        } catch (failure) {
            if (failure instanceof SyntaxError) {
                setError(t("whatsapp.invalidJson", { message: failure.message }));
            } else {
                setError(
                    failure instanceof Error && failure.message
                        ? failure.message
                        : t("whatsapp.schemaError"),
                );
            }
        } finally {
            setSaving(false);
        }
    };

    return (
        <SofaDrawer
            open={open}
            onOpenChange={onOpenChange}
            title={title}
            description={t("whatsapp.schemaDescription")}
            closeLabel={t("whatsapp.close")}
            size="lg"
            footer={
                <>
                    <SofaButton variant="subtle" onClick={() => onOpenChange(false)}>
                        {t("whatsapp.close")}
                    </SofaButton>
                    <SofaButton variant="primary" loading={saving} onClick={() => void save()}>
                        {t("whatsapp.saveSchema")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-ch-drawer">
                {error !== "" && (
                    <SofaBanner tone="danger" title={t("whatsapp.schemaError")}>
                        {error}
                    </SofaBanner>
                )}
                {notice !== "" && (
                    <SofaBanner tone="success" title={notice} />
                )}
                <SofaField label={t("whatsapp.configJson")} htmlFor="poph-ch-config">
                    {(control) => (
                        <SofaTextarea
                            {...control}
                            className="poph-ch-mono"
                            rows={12}
                            value={config}
                            spellCheck={false}
                            onChange={(event) => setConfig(event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaField
                    label={t("whatsapp.secretsJson")}
                    hint={t("whatsapp.secretsHint")}
                    htmlFor="poph-ch-secrets"
                >
                    {(control) => (
                        <SofaTextarea
                            {...control}
                            className="poph-ch-mono"
                            rows={5}
                            value={secrets}
                            spellCheck={false}
                            onChange={(event) => setSecrets(event.target.value)}
                        />
                    )}
                </SofaField>
            </div>
        </SofaDrawer>
    );
}
