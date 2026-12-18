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
    getOrgIntegration,
    readOrgWhatsappState,
    updateOrgIntegration,
    type Integration,
    type OrgIntegrationUpdate,
    type PluginManifest,
} from "../../api/integrations";
import type { Agent } from "../../api/agents";
import type { Department } from "../../api/structure";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import {
    activeDepartments,
    integrationDepartment,
    type WhatsappConnection,
} from "./channelData";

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
    agents?: Agent[];
    departments?: Department[];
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
    agents = [],
    departments = [],
}: WhatsappDrawerProps) {
    const { translate: t } = useI18n();
    const [live, setLive] = useState(connection);
    const [autoAnswer, setAutoAnswer] = useState(true);
    const [selectedAgentId, setSelectedAgentId] = useState(connection?.agent?.id ?? "");
    const [selectedDepartmentId, setSelectedDepartmentId] = useState(
        connection?.agent === null ? (connection?.department?.id ?? "") : "",
    );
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
        setSelectedAgentId(connection?.agent?.id ?? "");
        setSelectedDepartmentId(
            connection?.agent === null ? (connection?.department?.id ?? "") : "",
        );
        setNotice("");
        setError("");
        setStateError("");
    }, [open, connection]);

    useEffect(() => {
        if (!open) return;
        if (selectedAgentId !== "" || selectedDepartmentId !== "") return;
        const active = activeDepartments(departments);
        if (active.length === 1 && active[0] !== undefined) {
            setSelectedDepartmentId(active[0].id);
        }
    }, [open, selectedAgentId, selectedDepartmentId, departments]);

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
    const activeDepartmentList = activeDepartments(departments);
    const assistantOptions = agents.filter((agent) => agent.status === "active");
    if (
        live.agent !== null &&
        !assistantOptions.some((agent) => agent.id === live.agent!.id)
    ) {
        assistantOptions.push(live.agent);
    }
    const departmentOptions = [...activeDepartmentList];
    if (
        live.department !== null &&
        live.department.status !== "archived" &&
        !departmentOptions.some((department) => department.id === live.department!.id)
    ) {
        departmentOptions.push(live.department);
    }
    const currentAgentId = live.agent?.id ?? "";
    const currentDepartmentId = live.department?.id ?? "";
    const agentChanged = selectedAgentId !== currentAgentId;
    const departmentChanged =
        selectedAgentId === "" && selectedDepartmentId !== currentDepartmentId;
    const statusChanged = autoAnswer !== (integration.status !== "inactive");
    const dirty = agentChanged || departmentChanged || statusChanged;
    const needsDepartment =
        selectedAgentId === "" &&
        activeDepartmentList.length > 0 &&
        selectedDepartmentId === "";
    const selectedDepartment =
        departmentOptions.find((department) => department.id === selectedDepartmentId) ?? null;
    const targetAgent =
        assistantOptions.find((agent) => agent.id === selectedAgentId) ?? null;
    let effectText = "";
    if (selectedAgentId !== "" && agentChanged && targetAgent !== null) {
        effectText = t("channels.changeAssistantEffect", {
            assistant: targetAgent.name,
        });
    } else if (selectedAgentId === "" && departmentChanged && selectedDepartment !== null) {
        effectText = t("channels.changeAssistantEffectNone", {
            department: selectedDepartment.name,
        });
    }

    const chooseAgent = (value: string) => {
        setSelectedAgentId(value);
        if (value !== "") return;
        if (selectedDepartmentId !== "") return;
        if (live.department !== null && activeDepartmentList.some((item) => item.id === live.department!.id)) {
            setSelectedDepartmentId(live.department.id);
            return;
        }
        if (activeDepartmentList.length === 1 && activeDepartmentList[0] !== undefined) {
            setSelectedDepartmentId(activeDepartmentList[0].id);
        }
    };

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
        if (saving || needsDepartment) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const body: OrgIntegrationUpdate = {};
            if (statusChanged || (advanced && !agentChanged && !departmentChanged)) {
                body.status = autoAnswer ? "active" : "inactive";
            }
            if (agentChanged || departmentChanged) {
                if (selectedAgentId === "") {
                    body.agent_id = null;
                    if (selectedDepartmentId !== "") {
                        body.configuration = { department_id: selectedDepartmentId };
                    }
                } else {
                    body.agent_id = selectedAgentId;
                }
            }
            const updated = await updateOrgIntegration(
                orgId,
                integration.id,
                integration.version,
                body,
            );
            const nextAgent =
                updated.agent_id === null || updated.agent_id === undefined
                    ? null
                    : (assistantOptions.find((agent) => agent.id === updated.agent_id) ?? null);
            const nextDepartment = integrationDepartment(updated, departmentOptions);
            const next: WhatsappConnection = {
                ...live,
                integration: updated,
                agent: nextAgent,
                department: nextDepartment,
            };
            setLive(next);
            setSelectedAgentId(nextAgent?.id ?? "");
            setSelectedDepartmentId(nextDepartment?.id ?? "");
            setNotice(t("whatsapp.saved"));
            onSaved(updated);
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                setError(t("matrix.conflict"));
                try {
                    const fresh = await getOrgIntegration(orgId, integration.id);
                    const freshAgent =
                        fresh.agent_id === null || fresh.agent_id === undefined
                            ? null
                            : (assistantOptions.find((agent) => agent.id === fresh.agent_id) ??
                              (live.agent?.id === fresh.agent_id ? live.agent : null));
                    const freshDepartment = integrationDepartment(fresh, departmentOptions);
                    setLive({
                        ...live,
                        integration: fresh,
                        agent: freshAgent,
                        department: freshDepartment,
                    });
                } catch {
                    setError(t("matrix.conflict"));
                }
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
                        disabled={(!dirty && !advanced) || needsDepartment}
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
                    label={t("channels.changeAssistant")}
                    hint={
                        selectedAgentId === ""
                            ? selectedDepartment !== null
                                ? t("whatsapp.noAssistantLinkedHint", {
                                      department: selectedDepartment.name,
                                  })
                                : undefined
                            : t("whatsapp.linkedAssistantHint")
                    }
                    htmlFor="poph-ch-wa-agent"
                >
                    {(control) => (
                        <SofaSelect
                            {...control}
                            value={selectedAgentId}
                            onChange={(event) => chooseAgent(event.target.value)}
                        >
                            <option value="">{t("whatsapp.noAssistantLinked")}</option>
                            {assistantOptions.map((agent) => (
                                <option key={agent.id} value={agent.id}>
                                    {agent.name}
                                </option>
                            ))}
                        </SofaSelect>
                    )}
                </SofaField>

                {selectedAgentId === "" && activeDepartmentList.length > 0 && (
                    <SofaField
                        label={t("whatsapp.departmentLabel")}
                        hint={needsDepartment ? t("whatsapp.departmentRequired") : undefined}
                        htmlFor="poph-ch-wa-department"
                    >
                        {(control) => (
                            <SofaSelect
                                {...control}
                                value={selectedDepartmentId}
                                onChange={(event) => setSelectedDepartmentId(event.target.value)}
                            >
                                {selectedDepartmentId === "" && (
                                    <option value="">{t("conversation.departmentNone")}</option>
                                )}
                                {departmentOptions.map((department) => (
                                    <option key={department.id} value={department.id}>
                                        {department.name}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                )}

                {effectText !== "" && (
                    <p className="poph-ch-drawer__effect" role="status">
                        {effectText}
                    </p>
                )}

                {selectedAgentId !== "" && (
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
