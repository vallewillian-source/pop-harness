import { useEffect, useState } from "react";
import {
    IconLogOut,
    IconRefresh,
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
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
import { personNameFallback } from "../../api/people";
import type { Person } from "../../extensions/registry";
import { usePeople } from "../../hooks/usePeople";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import {
    activeDepartments,
    channelOwner,
    integrationDepartment,
    type ChannelOwner,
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

const NO_TARGET = "";
const AGENT_PREFIX = "agent:";
const MEMBER_PREFIX = "member:";

function agentTarget(agentId: string): string {
    return `${AGENT_PREFIX}${agentId}`;
}

function memberTarget(actorId: string): string {
    return `${MEMBER_PREFIX}${actorId}`;
}

function targetAgentId(target: string): string {
    return target.startsWith(AGENT_PREFIX) ? target.slice(AGENT_PREFIX.length) : "";
}

function targetActorId(target: string): string | null {
    return target.startsWith(MEMBER_PREFIX) ? target.slice(MEMBER_PREFIX.length) : null;
}

function targetForOwner(owner: ChannelOwner | undefined): string {
    if (owner === undefined) return NO_TARGET;
    if (owner.kind === "agent") return agentTarget(owner.agent.id);
    if (owner.kind === "member") return memberTarget(owner.person.actorId);
    return NO_TARGET;
}

function nextConnection(
    base: WhatsappConnection,
    updated: Integration,
    assistantOptions: Agent[],
    departmentOptions: Department[],
    people: readonly Person[],
): WhatsappConnection {
    const nextAgent =
        updated.agent_id === null || updated.agent_id === undefined
            ? null
            : (assistantOptions.find((agent) => agent.id === updated.agent_id) ??
              (base.agent?.id === updated.agent_id ? base.agent : null));
    const nextDepartment = integrationDepartment(updated, departmentOptions);
    const knownPeople = [...people];
    if (base.owner.kind === "member") knownPeople.push(base.owner.person);
    const owner = channelOwner(updated, nextAgent, nextDepartment, knownPeople);
    return {
        ...base,
        integration: updated,
        agent: nextAgent,
        department: nextDepartment,
        owner,
    };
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
    const { people } = usePeople(orgId);
    const [live, setLive] = useState(connection);
    const [autoAnswer, setAutoAnswer] = useState(true);
    const [selectedTarget, setSelectedTarget] = useState(() =>
        targetForOwner(connection?.owner),
    );
    const [selectedDepartmentId, setSelectedDepartmentId] = useState(() =>
        connection?.owner.kind === "none" ? (connection?.department?.id ?? "") : "",
    );
    const [confirm, setConfirm] = useState<{
        body: OrgIntegrationUpdate;
        text: string;
    } | null>(null);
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
        setSelectedTarget(targetForOwner(connection?.owner));
        setSelectedDepartmentId(
            connection?.owner.kind === "none" ? (connection?.department?.id ?? "") : "",
        );
        setConfirm(null);
        setNotice("");
        setError("");
        setStateError("");
    }, [open, connection]);

    useEffect(() => {
        if (!open) return;
        if (selectedTarget !== NO_TARGET || selectedDepartmentId !== "") return;
        const active = activeDepartments(departments);
        if (active.length === 1 && active[0] !== undefined) {
            setSelectedDepartmentId(active[0].id);
        }
    }, [open, selectedTarget, selectedDepartmentId, departments]);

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
    const currentAgent = live.owner.kind === "agent" ? live.owner.agent : live.agent;
    if (
        currentAgent !== null &&
        !assistantOptions.some((agent) => agent.id === currentAgent.id)
    ) {
        assistantOptions.push(currentAgent);
    }
    const memberOptions: Person[] = [];
    const memberSeen = new Set<string>();
    for (const person of people) {
        if (memberSeen.has(person.actorId)) continue;
        memberSeen.add(person.actorId);
        memberOptions.push(person);
    }
    if (live.owner.kind === "member" && !memberSeen.has(live.owner.person.actorId)) {
        memberOptions.push(live.owner.person);
    }
    const departmentOptions = [...activeDepartmentList];
    if (
        live.department !== null &&
        live.department.status !== "archived" &&
        !departmentOptions.some((department) => department.id === live.department!.id)
    ) {
        departmentOptions.push(live.department);
    }
    const currentTarget = targetForOwner(live.owner);
    const selectedAgentId = targetAgentId(selectedTarget);
    const selectedActorId = targetActorId(selectedTarget);
    const selectedIsAgent = selectedAgentId !== "";
    const selectedIsNone = selectedTarget === NO_TARGET;
    const selectedMember: Person | null =
        selectedActorId === null
            ? null
            : (memberOptions.find((person) => person.actorId === selectedActorId) ??
               (live.owner.kind === "member" &&
               live.owner.person.actorId === selectedActorId
                   ? live.owner.person
                   : {
                         actorId: selectedActorId,
                         name: personNameFallback(selectedActorId),
                     }));
    const currentDepartmentId = live.department?.id ?? "";
    const ownerChanged = selectedTarget !== currentTarget;
    const departmentChanged =
        selectedIsNone && selectedDepartmentId !== currentDepartmentId;
    const statusChanged =
        selectedIsAgent && autoAnswer !== (integration.status !== "inactive");
    const dirty = ownerChanged || departmentChanged || statusChanged;
    const needsDepartment =
        selectedIsNone &&
        activeDepartmentList.length > 0 &&
        selectedDepartmentId === "";
    const selectedDepartment =
        departmentOptions.find((department) => department.id === selectedDepartmentId) ?? null;
    const targetAgent =
        selectedAgentId === ""
            ? null
            : (assistantOptions.find((agent) => agent.id === selectedAgentId) ?? null);
    let effectText = "";
    if (selectedMember !== null) {
        if (ownerChanged) {
            effectText = t("channels.changeOwnerEffectMember", {
                name: selectedMember.name,
            });
        }
    } else if (selectedIsNone) {
        if (ownerChanged || departmentChanged) {
            effectText =
                selectedDepartment !== null
                    ? t("channels.changeAssistantEffectNone", {
                          department: selectedDepartment.name,
                      })
                    : t("channels.changeOwnerEffectNoneNoDepartment");
        }
    } else if (ownerChanged && targetAgent !== null) {
        effectText = t("channels.changeAssistantEffect", {
            assistant: targetAgent.name,
        });
    }
    const canSave = !needsDepartment && (dirty || (advanced && selectedIsAgent));
    const ownerHint = selectedIsNone
        ? selectedDepartment !== null
            ? t("whatsapp.noAssistantLinkedHint", {
                  department: selectedDepartment.name,
              })
            : undefined
        : selectedMember !== null
          ? t("whatsapp.memberSummary", { name: selectedMember.name })
          : t("whatsapp.linkedAssistantHint");

    const chooseTarget = (value: string) => {
        setSelectedTarget(value);
        if (value !== NO_TARGET) return;
        if (selectedDepartmentId !== "") return;
        if (live.department !== null && activeDepartmentList.some((item) => item.id === live.department!.id)) {
            setSelectedDepartmentId(live.department.id);
            return;
        }
        if (activeDepartmentList.length === 1 && activeDepartmentList[0] !== undefined) {
            setSelectedDepartmentId(activeDepartmentList[0].id);
        }
    };

    const buildBody = (): OrgIntegrationUpdate => {
        const body: OrgIntegrationUpdate = {};
        if (
            selectedIsAgent &&
            (statusChanged || (advanced && !ownerChanged && !departmentChanged))
        ) {
            body.status = autoAnswer ? "active" : "inactive";
        }
        if (ownerChanged || departmentChanged) {
            if (selectedMember !== null) {
                body.owner_actor_id = selectedMember.actorId;
            } else if (selectedIsNone) {
                body.agent_id = null;
                if (selectedDepartmentId !== "") {
                    body.configuration = { department_id: selectedDepartmentId };
                }
            } else if (selectedAgentId !== "") {
                body.agent_id = selectedAgentId;
            }
        }
        return body;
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

    const persist = async (body: OrgIntegrationUpdate) => {
        if (saving) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const updated = await updateOrgIntegration(
                orgId,
                integration.id,
                integration.version,
                body,
            );
            const next = nextConnection(
                live,
                updated,
                assistantOptions,
                departmentOptions,
                people,
            );
            setLive(next);
            setSelectedTarget(targetForOwner(next.owner));
            setSelectedDepartmentId(
                next.owner.kind === "none" ? (next.department?.id ?? "") : "",
            );
            setConfirm(null);
            setNotice(t("whatsapp.saved"));
            onSaved(updated);
        } catch (failure) {
            setConfirm(null);
            if (failure instanceof ApiError && failure.status === 412) {
                setError(t("matrix.conflict"));
                try {
                    const fresh = await getOrgIntegration(orgId, integration.id);
                    setLive(
                        nextConnection(
                            live,
                            fresh,
                            assistantOptions,
                            departmentOptions,
                            people,
                        ),
                    );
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

    const requestSave = () => {
        if (saving || needsDepartment) return;
        const body = buildBody();
        if (ownerChanged) {
            setConfirm({ body, text: effectText });
            return;
        }
        void persist(body);
    };

    const title = advanced
        ? t("whatsapp.technicalTitle", { id: integration.id })
        : t("whatsapp.manageTitle", { phone });

    return (
        <>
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
                        disabled={!canSave}
                        onClick={requestSave}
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
                    label={t("channels.answeredBy")}
                    hint={ownerHint}
                    htmlFor="poph-ch-wa-agent"
                >
                    {(control) => (
                        <>
                            <SofaSelect
                                {...control}
                                value={selectedTarget}
                                onChange={(event) => chooseTarget(event.target.value)}
                            >
                                {assistantOptions.map((agent) => (
                                    <option
                                        key={agentTarget(agent.id)}
                                        value={agentTarget(agent.id)}
                                    >
                                        {agent.name}
                                    </option>
                                ))}
                                {memberOptions.length > 0 && (
                                    <optgroup label={t("whatsapp.teamMembers")}>
                                        {memberOptions.map((person) => (
                                            <option
                                                key={memberTarget(person.actorId)}
                                                value={memberTarget(person.actorId)}
                                            >
                                                {person.name}
                                            </option>
                                        ))}
                                    </optgroup>
                                )}
                                <option value={NO_TARGET}>
                                    {t("whatsapp.noAssistantLinked")}
                                </option>
                            </SofaSelect>
                            {selectedMember !== null && (
                                <div className="poph-ch-drawer__member">
                                    <SofaAvatar
                                        name={selectedMember.name}
                                        size={24}
                                        identity="members"
                                    />
                                    <span>{selectedMember.name}</span>
                                </div>
                            )}
                        </>
                    )}
                </SofaField>

                {selectedIsNone && activeDepartmentList.length > 0 && (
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

                {selectedIsAgent && (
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
        {confirm !== null && (
            <SofaConfirmDialog
                open
                onOpenChange={(value) => {
                    if (!value) setConfirm(null);
                }}
                title={t("channels.changeOwnerTitle")}
                description={confirm.text}
                confirmLabel={t("channels.changeOwnerConfirm")}
                cancelLabel={t("whatsapp.disconnectCancel")}
                closeLabel={t("whatsapp.close")}
                loading={saving}
                onConfirm={() => {
                    if (confirm !== null) void persist(confirm.body);
                }}
            />
        )}
        </>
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
