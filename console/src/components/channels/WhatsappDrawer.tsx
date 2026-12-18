import { useEffect, useState } from "react";
import {
    IconLogOut,
    IconRefresh,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaDrawer,
    SofaField,
    SofaSelect,
    SofaStatusIndicator,
    SofaSwitch,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import {
    getManifest,
    readOrgWhatsappState,
    updateOrgIntegration,
    type Integration,
    type PluginManifest,
} from "../../api/integrations";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { WhatsappConnection } from "./channelData";

export type WhatsappDrawerProps = {
    open: boolean;
    orgId: string;
    connection: WhatsappConnection | null;
    advanced: boolean;
    onOpenChange: (open: boolean) => void;
    onSaved: (integration: Integration) => void;
    onDisconnect: (connection: WhatsappConnection) => void;
    onChangeDevice: (connection: WhatsappConnection) => void;
    onOpenSchema: (row: { integration: Integration; agent: WhatsappConnection["agent"] }) => void;
};

function tone(state: string): SofaStatusTone {
    if (state === "connected") return "success";
    if (state === "awaiting_scan" || state === "connecting") return "attention";
    if (state === "disconnected") return "danger";
    return "muted";
}

function stateLabel(state: string, t: ReturnType<typeof useI18n>["translate"]): string {
    switch (state) {
        case "connected":
            return t("whatsapp.statusConnected");
        case "awaiting_scan":
            return t("whatsapp.statusAwaitingScan");
        case "connecting":
            return t("whatsapp.statusConnecting");
        default:
            return t("whatsapp.statusDisconnected");
    }
}

function message(failure: unknown, fallback: string): string {
    return failure instanceof Error && failure.message ? failure.message : fallback;
}

export function WhatsappDrawer({
    open,
    orgId,
    connection,
    advanced,
    onOpenChange,
    onSaved,
    onDisconnect,
    onChangeDevice,
    onOpenSchema,
}: WhatsappDrawerProps) {
    const { translate: t } = useI18n();
    const [live, setLive] = useState(connection);
    const [autoAnswer, setAutoAnswer] = useState(true);
    const [manifest, setManifest] = useState<PluginManifest | null>(null);
    const [busy, setBusy] = useState(false);
    const [saving, setSaving] = useState(false);
    const [notice, setNotice] = useState("");
    const [error, setError] = useState("");
    const [stateError, setStateError] = useState("");

    useEffect(() => {
        if (!open) return;
        setLive(connection);
        setAutoAnswer(connection?.integration.status !== "inactive");
        setNotice("");
        setError("");
        setStateError("");
    }, [open, connection]);

    useEffect(() => {
        if (!open || !advanced || connection === null) return;
        let alive = true;
        getManifest(orgId, connection.integration.kind)
            .then((value) => {
                if (alive) setManifest(value);
            })
            .catch(() => {
                if (alive) setManifest(null);
            });
        return () => {
            alive = false;
        };
    }, [open, advanced, orgId, connection]);

    if (live === null) return null;

    const integration = live.integration;
    const phone = formatPhone(live.phone) || t("whatsapp.noPhone");
    const dirty = autoAnswer !== (integration.status !== "inactive");

    const verify = async () => {
        if (busy) return;
        setBusy(true);
        setError("");
        setStateError("");
        setNotice("");
        try {
            const state = await readOrgWhatsappState(orgId, integration.id);
            const updated: WhatsappConnection = {
                ...live,
                state: state.connection_state,
                connected: state.connection_state === "connected",
            };
            setLive(updated);
            setNotice(
                t("whatsapp.connectionOk") +
                    (state.connection_state === "connected"
                        ? ""
                        : ` · ${stateLabel(state.connection_state, t)}`),
            );
        } catch (failure) {
            setStateError(message(failure, t("whatsapp.connectErrorTitle")));
        } finally {
            setBusy(false);
        }
    };

    const save = async () => {
        if (saving) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const updated = await updateOrgIntegration(
                orgId,
                integration.id,
                integration.version,
                { status: autoAnswer ? "active" : "inactive" },
            );
            const next: WhatsappConnection = {
                ...live,
                integration: updated,
            };
            setLive(next);
            setNotice(t("whatsapp.saved"));
            onSaved(updated);
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                setError(t("matrix.conflict"));
            } else {
                setError(message(failure, t("whatsapp.saveError")));
            }
        } finally {
            setSaving(false);
        }
    };

    const title = advanced
        ? t("whatsapp.technicalTitle", { id: integration.id })
        : t("whatsapp.manageTitle", { phone });

    return (
        <SofaDrawer
            open={open}
            onOpenChange={onOpenChange}
            title={title}
            description={
                advanced ? t("whatsapp.technicalDescription") : t("whatsapp.manageDescription")
            }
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
                        disabled={!dirty && !advanced}
                        onClick={() => void save()}
                    >
                        {t("whatsapp.save")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-ch-drawer">
                <SofaCard padding="md" className="poph-ch-drawer__status">
                    <div className="poph-ch-drawer__status-line">
                        <SofaStatusIndicator tone={tone(live.state)}>
                            {advanced
                                ? `${live.state} (raw state: ${live.state === "connected" ? "open" : live.state})`
                                : live.state === "connected"
                                  ? t("whatsapp.connectionOk")
                                  : stateLabel(live.state, t)}
                        </SofaStatusIndicator>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            icon={<IconRefresh size={14} aria-hidden="true" />}
                            loading={busy}
                            onClick={() => void verify()}
                        >
                            {t("whatsapp.verifyNow")}
                        </SofaButton>
                    </div>
                    {stateError !== "" && (
                        <p className="poph-ch-drawer__error" role="alert">
                            {stateError}
                        </p>
                    )}
                </SofaCard>

                {notice !== "" && (
                    <SofaBanner tone="success" title={notice} />
                )}
                {error !== "" && (
                    <SofaBanner tone="danger" title={t("whatsapp.saveError")}>
                        {error}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("whatsapp.linkedAssistant")}
                    hint={
                        live.agent === null
                            ? live.department === null
                                ? undefined
                                : t("whatsapp.noAssistantLinkedHint", {
                                      department: live.department.name,
                                  })
                            : `${t("whatsapp.linkedAssistantHint")} ${t("whatsapp.moveAssistantHint")}`
                    }
                    htmlFor="poph-ch-wa-agent"
                >
                    {(control) =>
                        live.agent !== null ? (
                            <SofaSelect {...control} value={live.agent.id} disabled>
                                <option value={live.agent.id}>{live.agent.name}</option>
                            </SofaSelect>
                        ) : (
                            <SofaSelect {...control} value="" disabled>
                                <option value="">{t("whatsapp.noAssistantLinked")}</option>
                            </SofaSelect>
                        )
                    }
                </SofaField>

                {live.agent !== null && (
                    <SofaSwitch
                        label={t("whatsapp.autoAnswer")}
                        description={t("whatsapp.autoAnswerHint")}
                        checked={autoAnswer}
                        onChange={(event) => setAutoAnswer(event.target.checked)}
                    />
                )}

                <SofaCard padding="md" className="poph-ch-drawer__device">
                    <h3 className="poph-ch-drawer__card-title">
                        {live.connected
                            ? t("whatsapp.deviceConnected")
                            : t("whatsapp.deviceDisconnected")}
                    </h3>
                    <p className="poph-ch-drawer__card-text">
                        {live.connected
                            ? t("whatsapp.deviceConnectedText")
                            : t("channels.reconnectHint")}
                    </p>
                    <div className="poph-ch-drawer__actions">
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => onChangeDevice(live)}
                        >
                            {t("whatsapp.changeDevice")}
                        </SofaButton>
                        <SofaButton
                            variant="danger"
                            size="sm"
                            icon={<IconLogOut size={14} aria-hidden="true" />}
                            disabled={!live.connected}
                            onClick={() => onDisconnect(live)}
                        >
                            {t("whatsapp.disconnect")}
                        </SofaButton>
                    </div>
                </SofaCard>

                {advanced && (
                    <>
                        <div className="poph-ch-techbox">
                            <p className="poph-ch-techbox__title">
                                {t("whatsapp.technicalParams")}
                            </p>
                            <TechRow label={t("whatsapp.integrationId")} value={integration.id} />
                            <TechRow
                                label={t("whatsapp.evolutionInstance")}
                                value={live.instance || t("element.none")}
                            />
                            <TechRow
                                label={t("whatsapp.manifestVersion")}
                                value={
                                    manifest === null
                                        ? t("channels.noPlugin")
                                        : `${manifest.name} v${manifest.version}`
                                }
                            />
                            <TechRow
                                label={t("whatsapp.secret")}
                                value={
                                    integration.has_secret
                                        ? t("whatsapp.secretSavedHidden")
                                        : t("whatsapp.noSecret")
                                }
                            />
                            <TechRow
                                label={t("whatsapp.lastHeartbeat")}
                                value={t("whatsapp.noHeartbeat")}
                            />
                        </div>
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() =>
                                onOpenSchema({ integration: live.integration, agent: live.agent })
                            }
                        >
                            {t("whatsapp.editSchema")}
                        </SofaButton>
                    </>
                )}
            </div>
        </SofaDrawer>
    );
}

function TechRow({ label, value }: { label: string; value: string }) {
    return (
        <div className="poph-ch-techbox__row">
            <span className="poph-ch-techbox__label">{label}</span>
            <span className="poph-ch-techbox__value">{value}</span>
        </div>
    );
}
