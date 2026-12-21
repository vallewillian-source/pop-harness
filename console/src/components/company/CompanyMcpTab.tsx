import { useCallback, useEffect, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Org } from "../../api/client";
import {
    getMcpSettings,
    isExternalActionPolicy,
    isMcpVersionConflict,
    updateMcpSettings,
    versionConflictCurrent,
    type ExternalActionPolicy,
    type McpSettings,
    type UpdateMcpSettings,
} from "../../api/mcp";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import type { TranslationParams } from "../../i18n/types";
import { useSession } from "../../session/Session";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { useGuardChanges } from "../GuardChanges";
import { McpActivity } from "./mcp/McpActivity";
import { McpConnect } from "./mcp/McpConnect";
import { McpKeys } from "./mcp/McpKeys";
import { McpSafety } from "./mcp/McpSafety";
import { McpStatus } from "./mcp/McpStatus";
import { McpToolsets } from "./mcp/McpToolsets";
import { mcpDocsUrl, type McpCopyHandler } from "./mcp/mcpSnippets";
import "../../styles/mcp.css";

const DEFAULT_POLICY: ExternalActionPolicy = "confirm_when_supported";

function useNarrow(): boolean {
    const supported =
        typeof window !== "undefined" && typeof window.matchMedia === "function";
    const [narrow, setNarrow] = useState(
        () => supported && window.matchMedia("(max-width: 780px)").matches,
    );
    useEffect(() => {
        if (!supported) return;
        const query = window.matchMedia("(max-width: 780px)");
        const sync = () => setNarrow(query.matches);
        sync();
        if (typeof query.addEventListener !== "function") return;
        query.addEventListener("change", sync);
        return () => query.removeEventListener("change", sync);
    }, [supported]);
    return narrow;
}

function policyOf(value: string): ExternalActionPolicy {
    return isExternalActionPolicy(value) ? value : DEFAULT_POLICY;
}

function toolsetMap(settings: McpSettings): Record<string, boolean> {
    const map: Record<string, boolean> = {};
    for (const toolset of settings.toolsets) map[toolset.id] = toolset.enabled;
    return map;
}

function writeMap(settings: McpSettings): Record<string, boolean> {
    const map: Record<string, boolean> = {};
    for (const toolset of settings.toolsets) map[toolset.id] = toolset.writes;
    return map;
}

export type CompanyMcpTabProps = {
    org: Org;
};

type Notice = {
    text: string;
    tone: "success" | "danger";
};

export function CompanyMcpTab({ org }: CompanyMcpTabProps) {
    const { translate: t } = useI18n();
    const { canAdmin } = useSession();
    const ui = useUiConfig();
    const guard = useGuardChanges();
    const narrow = useNarrow();

    const [settings, setSettings] = useState<McpSettings | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [enabled, setEnabled] = useState(false);
    const [policy, setPolicy] = useState<ExternalActionPolicy>(DEFAULT_POLICY);
    const [toolsets, setToolsets] = useState<Record<string, boolean>>({});
    const [writes, setWrites] = useState<Record<string, boolean>>({});
    const [notice, setNotice] = useState<Notice | null>(null);
    const [saveError, setSaveError] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [saving, setSaving] = useState(false);

    const applySettings = useCallback((value: McpSettings) => {
        setSettings(value);
        setEnabled(value.enabled);
        setPolicy(policyOf(value.external_actions));
        setToolsets(toolsetMap(value));
        setWrites(writeMap(value));
    }, []);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            const fresh = await getMcpSettings(org.id);
            applySettings(fresh);
            setConflict(null);
        } catch (failure) {
            setSettings(null);
            setError(
                failure instanceof ApiError ? failure.message : t("company.mcpLoadErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [applySettings, org.id, t]);

    useEffect(() => {
        setSettings(null);
        setNotice(null);
        setConflict(null);
        setSaveError(null);
        void load();
    }, [load]);

    const savedPolicy = settings === null ? DEFAULT_POLICY : policyOf(settings.external_actions);
    const dirty =
        settings !== null &&
        (enabled !== settings.enabled ||
            policy !== savedPolicy ||
            settings.toolsets.some((toolset) => {
                const active = toolsets[toolset.id] ?? toolset.enabled;
                const activeWrites = active && (writes[toolset.id] ?? toolset.writes);
                return active !== toolset.enabled || activeWrites !== toolset.writes;
            }));

    async function save(): Promise<boolean> {
        if (settings === null || saving) return false;
        setSaving(true);
        setSaveError(null);
        setConflict(null);
        setNotice(null);
        try {
            const body: UpdateMcpSettings = {
                enabled,
                external_actions: policy,
                toolsets: settings.toolsets.map((toolset) => {
                    const active = toolsets[toolset.id] ?? toolset.enabled;
                    return {
                        id: toolset.id,
                        enabled: active,
                        writes: active && (writes[toolset.id] ?? toolset.writes),
                    };
                }),
                version: settings.version,
            };
            const saved = await updateMcpSettings(org.id, body);
            applySettings(saved);
            setNotice({ text: t("company.mcpSaved"), tone: "success" });
            return true;
        } catch (failure) {
            if (isMcpVersionConflict(failure)) {
                const current = versionConflictCurrent(failure);
                setConflict(
                    current === undefined
                        ? t("company.mcpConflictBody")
                        : t("company.mcpConflictVersion", { version: current }),
                );
            } else {
                setSaveError(
                    failure instanceof ApiError ? failure.message : t("company.mcpSaveFailed"),
                );
            }
            return false;
        } finally {
            setSaving(false);
        }
    }

    useEffect(() => {
        guard.register({
            dirty,
            save: async () => {
                if (!dirty) return true;
                return save();
            },
        });
        return () => guard.register(null);
    }, [guard, dirty, saving, enabled, policy, toolsets, writes, settings, org.id, t]);

    async function reloadConflict() {
        try {
            const fresh = await getMcpSettings(org.id);
            setSettings(fresh);
            setToolsets((current) => {
                const next = { ...current };
                for (const toolset of fresh.toolsets) {
                    if (!(toolset.id in next)) next[toolset.id] = toolset.enabled;
                }
                return next;
            });
            setWrites((current) => {
                const next = { ...current };
                for (const toolset of fresh.toolsets) {
                    if (!(toolset.id in next)) next[toolset.id] = toolset.writes;
                }
                return next;
            });
            setConflict(null);
        } catch (failure) {
            setConflict(
                failure instanceof ApiError ? failure.message : t("company.mcpConflictBody"),
            );
        }
    }

    function discard() {
        if (settings === null) return;
        setEnabled(settings.enabled);
        setPolicy(savedPolicy);
        setToolsets(toolsetMap(settings));
        setWrites(writeMap(settings));
        setSaveError(null);
        setConflict(null);
    }

    const onCopy: McpCopyHandler = useCallback(
        (text: string, noticeKey: TranslationKey, params?: TranslationParams) => {
            const write = navigator.clipboard?.writeText;
            if (write === undefined) {
                setNotice({ text: t("company.mcpCopyFailed"), tone: "danger" });
                return;
            }
            write
                .call(navigator.clipboard, text)
                .then(() => setNotice({ text: t(noticeKey, params), tone: "success" }))
                .catch(() => setNotice({ text: t("company.mcpCopyFailed"), tone: "danger" }));
        },
        [t],
    );

    const onKeysNotice = useCallback(
        (message: string, tone: "success" | "danger") => setNotice({ text: message, tone }),
        [],
    );

    const readOnly = !canAdmin;

    return (
        <div className="poph-co-stack poph-mcp" data-layout={narrow ? "narrow" : "wide"}>
            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    className="poph-co-notice"
                    title={notice.text}
                    dismissLabel={t("company.dismiss")}
                    onDismiss={() => setNotice(null)}
                />
            )}
            {!canAdmin && (
                <SofaBanner tone="info" className="poph-co-notice">
                    {t("company.mcpForbidden")}
                </SofaBanner>
            )}
            {settings !== null && !settings.instance_enabled && (
                <SofaBanner
                    tone="warn"
                    className="poph-co-notice"
                    title={t("company.mcpInstanceDisabledTitle")}
                >
                    {t("company.mcpInstanceDisabledBody")}
                </SofaBanner>
            )}
            {conflict !== null && (
                <SofaBanner
                    tone="warn"
                    className="poph-co-notice"
                    title={t("company.mcpConflictTitle")}
                    action={
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => void reloadConflict()}
                        >
                            {t("company.mcpReload")}
                        </SofaButton>
                    }
                >
                    {conflict}
                </SofaBanner>
            )}
            {saveError !== null && (
                <SofaBanner
                    tone="danger"
                    className="poph-co-notice"
                    title={t("company.mcpSaveFailed")}
                >
                    {saveError}
                </SofaBanner>
            )}

            {loading && settings === null ? (
                <div
                    className="poph-co-panel poph-mcp-loading"
                    aria-busy="true"
                    aria-label={t("company.mcpSettingsLoading")}
                >
                    <SofaSkeleton lines={6} />
                </div>
            ) : error !== null && settings === null ? (
                <SofaCard className="poph-co-state">
                    <SofaErrorState
                        title={t("company.mcpLoadErrorTitle")}
                        description={error}
                        retry={{ label: t("company.retry"), onClick: () => void load() }}
                    />
                </SofaCard>
            ) : settings !== null ? (
                <>
                    <div className="poph-mcp-grid">
                        <McpStatus
                            settings={settings}
                            enabled={enabled}
                            onEnabledChange={setEnabled}
                            onCopy={onCopy}
                            readOnly={readOnly}
                        />
                        <McpSafety
                            settings={settings}
                            policy={policy}
                            onPolicyChange={setPolicy}
                            readOnly={readOnly}
                        />
                    </div>
                    <div className="poph-mcp-grid__wide">
                        <McpToolsets
                            toolsets={settings.toolsets}
                            enabled={toolsets}
                            writes={writes}
                            onToggle={(id, value) =>
                                setToolsets((current) => ({ ...current, [id]: value }))
                            }
                            onToggleWrites={(id, value) =>
                                setWrites((current) => ({ ...current, [id]: value }))
                            }
                            readOnly={readOnly}
                        />
                    </div>
                    {!readOnly && (
                        <div
                            className="poph-co-savebar"
                            role="group"
                            aria-label={t("company.mcpSave")}
                        >
                            <span className="poph-co-savebar__state">
                                {dirty
                                    ? t("company.mcpUnsaved")
                                    : t("company.nothingToSave")}
                            </span>
                            <div className="poph-co-savebar__actions">
                                <SofaButton
                                    variant="secondary"
                                    disabled={!dirty || saving}
                                    onClick={discard}
                                >
                                    {t("company.discard")}
                                </SofaButton>
                                <SofaButton
                                    variant="primary"
                                    loading={saving}
                                    disabled={!dirty || saving}
                                    onClick={() => void save()}
                                >
                                    {t("company.mcpSave")}
                                </SofaButton>
                            </div>
                        </div>
                    )}
                    <div className="poph-mcp-grid__wide">
                        <McpKeys
                            orgId={org.id}
                            canManage={canAdmin}
                            endpointUrl={settings.endpoint_url}
                            narrow={narrow}
                            onCopy={onCopy}
                            onNotice={onKeysNotice}
                        />
                    </div>
                    <div className="poph-mcp-grid__wide">
                        <McpConnect
                            endpointUrl={settings.endpoint_url}
                            onCopy={onCopy}
                            docsUrl={mcpDocsUrl(ui.help.url)}
                        />
                    </div>
                    <div className="poph-mcp-grid__wide">
                        <McpActivity orgId={org.id} narrow={narrow} />
                    </div>
                </>
            ) : null}
        </div>
    );
}
