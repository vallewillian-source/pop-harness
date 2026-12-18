import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
    IconAlertTriangle,
    IconArrowLeft,
    IconArrowRight,
    IconCheck,
    IconMessage,
    IconPhone,
    IconRefresh,
    IconSend,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaEmptyState,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaSkeleton,
    SofaSpinner,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    KIND_WHATSAPP,
    createIntegration,
    createOrgIntegration,
    disconnectOrgWhatsapp,
    disconnectWhatsapp,
    explainWhatsappFailure,
    generateOrgWhatsappQr,
    generateWhatsappQr,
    qrSource,
    readOrgWhatsappState,
    readWhatsappState,
    type Integration,
    type WhatsappFailure,
    type WhatsappQr,
} from "../../api/integrations";
import type { Department } from "../../api/structure";
import {
    createTestConversation,
    sendTestMessage,
    type TurnEvent,
} from "../../api/testChat";
import { useChannelsData } from "../../components/channels/channelData";
import { useConsoleMode } from "../../components/shell/mode";
import { invalidateHomeData } from "../../components/shell/homeData";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { Agent } from "../../api/agents";
import { AgentAvatar } from "../../components/agents/AgentAvatar";
import "../../styles/channels.css";

const STEP_QUERY = "passo";
const AGENT_QUERY = "agente";
const DEPARTMENT_QUERY = "department";
const INTEGRATION_QUERY = "integration";
const NO_ASSISTANT = "none";
const STATE_POLL_MS = 4_000;
const QR_ROTATE_MS = 20_000;
const WAIT_LIMIT_MS = 180_000;
const MAX_CONSECUTIVE_STATE_ERRORS = 3;

function stepFrom(value: string | null): 1 | 2 | 3 {
    if (value === "2") return 2;
    if (value === "3") return 3;
    return 1;
}

function failureText(failure: unknown, fallback: string): string {
    return failure instanceof Error && failure.message ? failure.message : fallback;
}

function eventData(event: TurnEvent): Record<string, unknown> {
    return typeof event.data === "object" && event.data !== null
        ? (event.data as Record<string, unknown>)
        : {};
}

function eventText(value: unknown): string {
    return typeof value === "string" ? value : "";
}

export function ConnectWhatsapp() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const channels = useChannelsData(orgId);
    const [params, setParams] = useSearchParams();

    const agents = useMemo(
        () => (channels.home.data?.agents ?? []).filter((agent) => agent.status === "active"),
        [channels.home.data],
    );
    const departments = useMemo(
        () => channels.home.data?.departments ?? [],
        [channels.home.data],
    );
    const activeDepartments = useMemo(
        () => departments.filter((department) => department.status === "active"),
        [departments],
    );
    const step = stepFrom(params.get(STEP_QUERY));
    const replacing = params.get("trocar") === "1";
    const queryAgent = params.get(AGENT_QUERY) ?? "";
    const queryDepartment = params.get(DEPARTMENT_QUERY) ?? "";
    const queryIntegration = params.get(INTEGRATION_QUERY) ?? "";
    const [agentId, setAgentId] = useState(queryAgent);
    const [departmentId, setDepartmentId] = useState(queryDepartment);
    const [selected, setSelected] = useState<Agent | null>(null);
    const [integration, setIntegration] = useState<Integration | null>(null);
    const [prepareError, setPrepareError] = useState("");
    const [preparing, setPreparing] = useState(false);
    const preparingKey = useRef("");
    const qrStartedFor = useRef("");
    const qrInFlight = useRef(false);
    const stateInFlight = useRef(false);
    const liveCheckedFor = useRef("");
    const fromExistingFor = useRef("");
    const consecutiveStateErrors = useRef(0);
    const [liveChecking, setLiveChecking] = useState(false);
    const [waitingSince, setWaitingSince] = useState<number | null>(null);
    const waitingSinceRef = useRef<number | null>(null);
    const expiredRef = useRef(false);
    const agentRef = useRef<Agent | null>(null);
    const noAssistantRef = useRef(false);
    const integrationRef = useRef<Integration | null>(null);
    const goStepRef = useRef<(next: 1 | 2 | 3) => void>(() => undefined);
    const reloadHomeRef = useRef<() => void>(() => undefined);

    const [qr, setQr] = useState<WhatsappQr | null>(null);
    const [loadingQr, setLoadingQr] = useState(false);
    const [qrFailure, setQrFailure] = useState<WhatsappFailure | null>(null);
    const [expired, setExpired] = useState(false);
    const [polling, setPolling] = useState(false);
    const [pollFailure, setPollFailure] = useState("");
    const [phone, setPhone] = useState("");
    const [apiPhone, setApiPhone] = useState("");
    const [inbound, setInbound] = useState<string | null>(null);
    const livePhoneFor = useRef("");
    const pairingNumberRef = useRef("");
    const [pairingCode, setPairingCode] = useState("");
    const [pairingBusy, setPairingBusy] = useState(false);
    const [replaceBusy, setReplaceBusy] = useState(false);
    const [replaceError, setReplaceError] = useState("");

    const [testDraft, setTestDraft] = useState("");
    const [sendingTest, setSendingTest] = useState(false);
    const [testError, setTestError] = useState("");
    const [testResult, setTestResult] = useState<{
        inbound: string;
        outbound: string;
        seconds: string;
    } | null>(null);

    useEffect(() => {
        if (agentId === NO_ASSISTANT) return;
        if (agentId !== "" && agents.some((agent) => agent.id === agentId)) return;
        if (queryAgent === NO_ASSISTANT) {
            setAgentId(NO_ASSISTANT);
            return;
        }
        if (queryAgent !== "" && agents.some((agent) => agent.id === queryAgent)) {
            setAgentId(queryAgent);
            return;
        }
        const first = agents[0];
        if (first !== undefined) setAgentId(first.id);
    }, [agents, agentId, queryAgent]);

    useEffect(() => {
        setSelected(agents.find((agent) => agent.id === agentId) ?? null);
    }, [agents, agentId]);

    useEffect(() => {
        if (step === 1) preparingKey.current = "";
    }, [step]);

    const noAssistant = agentId === NO_ASSISTANT;
    const agent = selected;
    const existingChannel = useMemo(() => {
        if (agentId === NO_ASSISTANT) {
            if (queryIntegration === "") return null;
            return (
                channels.whatsappChannels.find(
                    (connection) =>
                        connection.agent === null &&
                        connection.integration.id === queryIntegration,
                ) ?? null
            );
        }
        const candidates = channels.whatsappChannels.filter(
            (connection) => connection.agent?.id === agentId,
        );
        if (candidates.length === 0) return null;
        const connected = candidates.filter(
            (connection) => connection.integration.connection_state === "connected",
        );
        return connected[connected.length - 1] ?? candidates[candidates.length - 1] ?? null;
    }, [channels.whatsappChannels, agentId, queryIntegration]);
    const existing = existingChannel?.integration ?? null;
    const existingDepartmentId = useMemo(() => {
        const value = existing?.configuration?.["department_id"];
        return typeof value === "string" ? value.trim() : "";
    }, [existing]);
    const validDepartmentId = activeDepartments.some((item) => item.id === departmentId)
        ? departmentId
        : "";
    const effectiveDepartmentId =
        validDepartmentId !== "" ? validDepartmentId : existingDepartmentId;
    const departmentName = useMemo(() => {
        if (effectiveDepartmentId === "") return "";
        return departments.find((item) => item.id === effectiveDepartmentId)?.name ?? "";
    }, [departments, effectiveDepartmentId]);
    const agentDepartment = useMemo(() => {
        const id = selected?.default_department_id;
        if (!id) return "";
        return departments.find((item) => item.id === id)?.name ?? "";
    }, [departments, selected]);
    const department = noAssistant ? departmentName : agentDepartment;

    useEffect(() => {
        if (agentId !== NO_ASSISTANT) return;
        if (validDepartmentId !== "") return;
        if (existing !== null) {
            if (
                existingDepartmentId !== "" &&
                activeDepartments.some((item) => item.id === existingDepartmentId)
            ) {
                setDepartmentId(existingDepartmentId);
            }
            return;
        }
        if (activeDepartments.length === 1 && activeDepartments[0] !== undefined) {
            setDepartmentId(activeDepartments[0].id);
        }
    }, [agentId, existing, activeDepartments, existingDepartmentId, validDepartmentId]);

    const connectedPhone = existingChannel?.phone ?? "";
    const displayPhone = apiPhone.trim() !== "" ? apiPhone.trim() : connectedPhone;

    const updateParams = useCallback(
        (change: (next: URLSearchParams) => void, replace = false) => {
            setParams(
                (current) => {
                    const next = new URLSearchParams(current);
                    change(next);
                    return next;
                },
                { replace },
            );
        },
        [setParams],
    );

    const goStep = useCallback(
        (next: 1 | 2 | 3) => {
            updateParams((newParams) => {
                newParams.set(STEP_QUERY, String(next));
                if (agentId === NO_ASSISTANT) {
                    newParams.set(AGENT_QUERY, NO_ASSISTANT);
                    if (validDepartmentId !== "") {
                        newParams.set(DEPARTMENT_QUERY, validDepartmentId);
                    } else {
                        newParams.delete(DEPARTMENT_QUERY);
                    }
                } else if (agentId !== "") {
                    newParams.set(AGENT_QUERY, agentId);
                    newParams.delete(DEPARTMENT_QUERY);
                    newParams.delete(INTEGRATION_QUERY);
                }
            });
        },
        [agentId, updateParams, validDepartmentId],
    );

    const openNoAssistant = () => {
        setAgentId(NO_ASSISTANT);
        setDepartmentId("");
        updateParams((next) => {
            next.set(AGENT_QUERY, NO_ASSISTANT);
            next.delete(STEP_QUERY);
            next.delete(DEPARTMENT_QUERY);
            next.delete(INTEGRATION_QUERY);
        });
    };

    agentRef.current = agent;
    noAssistantRef.current = noAssistant;
    integrationRef.current = integration;
    goStepRef.current = goStep;
    reloadHomeRef.current = channels.home.reload;

    useEffect(() => {
        if (step !== 2 || integration === null) return;
        if (!noAssistant && agent === null) return;
        const integrationId = integration.id;
        if (fromExistingFor.current !== integrationId) return;
        if (liveCheckedFor.current === integrationId) return;
        liveCheckedFor.current = integrationId;
        setLiveChecking(true);
        stateInFlight.current = true;
        let live = true;
        const request =
            noAssistant || agent === null
                ? readOrgWhatsappState(orgId, integrationId)
                : readWhatsappState(orgId, agent.id, integrationId);
        request
            .then((state) => {
                if (!live) return;
                if (state.phone) setApiPhone(state.phone);
                if (state.inbound) setInbound(state.inbound);
                setIntegration((current) =>
                    current !== null && current.id === integrationId
                        ? { ...current, connection_state: state.connection_state }
                        : current,
                );
                if (state.connection_state === "connected" && !replacing) {
                    goStepRef.current(3);
                }
            })
            .catch(() => {
                if (!live) return;
                setIntegration((current) =>
                    current !== null && current.id === integrationId
                        ? { ...current, connection_state: "disconnected" }
                        : current,
                );
            })
            .finally(() => {
                stateInFlight.current = false;
                if (live) setLiveChecking(false);
            });
        return () => {
            live = false;
        };
    }, [step, noAssistant, agent, integration, orgId, replacing]);

    useEffect(() => {
        if (step !== 2 && step !== 3) return;
        if (channels.home.data === null) return;
        if (!noAssistant && agent === null) return;
        if (existing !== null) {
            fromExistingFor.current = existing.id;
            setIntegration((current) =>
                current !== null && current.id === existing.id ? current : existing,
            );
            return;
        }
        if (step !== 2) return;
        if (noAssistant) {
            const key = `${orgId}:${NO_ASSISTANT}:${validDepartmentId}`;
            if (preparingKey.current === key) return;
            preparingKey.current = key;
            setPreparing(true);
            setPrepareError("");
            const configuration =
                validDepartmentId !== "" ? { department_id: validDepartmentId } : {};
            createOrgIntegration(orgId, {
                kind: KIND_WHATSAPP,
                status: "active",
                agent_id: null,
                configuration,
            })
                .then((created) => {
                    setIntegration(created);
                    updateParams((next) => {
                        next.set(AGENT_QUERY, NO_ASSISTANT);
                        if (validDepartmentId !== "") {
                            next.set(DEPARTMENT_QUERY, validDepartmentId);
                        }
                        next.set(INTEGRATION_QUERY, created.id);
                    }, true);
                    invalidateHomeData(orgId);
                    channels.home.reload();
                })
                .catch((failure: unknown) => {
                    setPrepareError(
                        failure instanceof ApiError &&
                            failure["code"] === "department_required"
                            ? t("whatsapp.departmentRequired")
                            : failureText(failure, t("whatsapp.prepareErrorTitle")),
                    );
                })
                .finally(() => setPreparing(false));
            return;
        }
        if (agent === null) return;
        const key = `${orgId}:${agent.id}`;
        if (preparingKey.current === key) return;
        preparingKey.current = key;
        setPreparing(true);
        setPrepareError("");
        createIntegration(orgId, agent.id, KIND_WHATSAPP, { status: "active" })
            .then((created) => {
                setIntegration(created);
                invalidateHomeData(orgId);
                channels.home.reload();
            })
            .catch((failure: unknown) => {
                setPrepareError(
                    failureText(failure, t("whatsapp.prepareErrorTitle")),
                );
            })
            .finally(() => setPreparing(false));
    }, [
        step,
        noAssistant,
        agent,
        existing,
        orgId,
        validDepartmentId,
        updateParams,
        channels.home,
        channels.home.data,
        t,
    ]);

    const resetWaiting = useCallback(() => {
        waitingSinceRef.current = null;
        setWaitingSince(null);
    }, []);

    const generate = useCallback(
        async (number?: string, refresh = false) => {
            if (qrInFlight.current) return;
            const currentAgentId = noAssistantRef.current
                ? null
                : (agentRef.current?.id ?? null);
            const currentIntegration = integrationRef.current;
            if (currentIntegration === null) return;
            if (!noAssistantRef.current && currentAgentId === null) return;
            const wasExpired = expiredRef.current;
            qrInFlight.current = true;
            if (!refresh) {
                qrStartedFor.current = currentIntegration.id;
                setLoadingQr(true);
                setQrFailure(null);
                setPollFailure("");
                setExpired(false);
                expiredRef.current = false;
                consecutiveStateErrors.current = 0;
                setPairingCode("");
            }
            try {
                const response =
                    currentAgentId === null
                        ? await generateOrgWhatsappQr(
                              orgId,
                              currentIntegration.id,
                              currentIntegration.version,
                              number,
                          )
                        : await generateWhatsappQr(
                              orgId,
                              currentAgentId,
                              currentIntegration.id,
                              currentIntegration.version,
                              number,
                          );
                setQr(response);
                if (response.phone) setApiPhone(response.phone);
                if (response.inbound) setInbound(response.inbound);
                setQrFailure(null);
                setIntegration((current) =>
                    current !== null && current.id === currentIntegration.id
                        ? { ...current, connection_state: response.connection_state }
                        : current,
                );
                if (response.connection_state === "connected" || response.state === "open") {
                    setPolling(false);
                    setPollFailure("");
                    resetWaiting();
                    goStepRef.current(3);
                } else {
                    setPolling(true);
                    if (waitingSinceRef.current === null || wasExpired) {
                        const startedAt = Date.now();
                        waitingSinceRef.current = startedAt;
                        setWaitingSince(startedAt);
                    }
                    if (response.pairing_code) {
                        setPairingCode(response.pairing_code);
                    } else if (refresh) {
                        setPairingCode("");
                    }
                }
            } catch (failure) {
                if (!refresh) {
                    setPolling(false);
                    setQrFailure(explainWhatsappFailure(failure));
                }
            } finally {
                qrInFlight.current = false;
                if (!refresh) setLoadingQr(false);
            }
        },
        [orgId, resetWaiting],
    );

    useEffect(() => {
        if (step !== 2 || integration === null) return;
        if (integration.connection_state === "connected") return;
        if (liveChecking) return;
        if (
            fromExistingFor.current === integration.id &&
            liveCheckedFor.current !== integration.id
        ) {
            return;
        }
        if (qr !== null || loadingQr) return;
        if (qrStartedFor.current === integration.id) return;
        qrStartedFor.current = integration.id;
        void generate();
    }, [step, integration, qr, loadingQr, liveChecking, generate]);

    useEffect(() => {
        if (!polling) return;
        let live = true;
        const interval = window.setInterval(() => {
            if (stateInFlight.current) return;
            const currentAgentId = noAssistantRef.current
                ? null
                : (agentRef.current?.id ?? null);
            const currentIntegration = integrationRef.current;
            if (currentIntegration === null) return;
            if (!noAssistantRef.current && currentAgentId === null) return;
            stateInFlight.current = true;
            const request =
                currentAgentId === null
                    ? readOrgWhatsappState(orgId, currentIntegration.id)
                    : readWhatsappState(orgId, currentAgentId, currentIntegration.id);
            request
                .then((state) => {
                    if (!live) return;
                    consecutiveStateErrors.current = 0;
                    if (state.phone) setApiPhone(state.phone);
                    if (state.inbound) setInbound(state.inbound);
                    setIntegration((current) =>
                        current !== null && current.id === currentIntegration.id
                            ? { ...current, connection_state: state.connection_state }
                            : current,
                    );
                    if (state.connection_state === "connected") {
                        setPolling(false);
                        setQr(null);
                        setPollFailure("");
                        resetWaiting();
                        invalidateHomeData(orgId);
                        reloadHomeRef.current();
                        goStepRef.current(3);
                    }
                })
                .catch((failure: unknown) => {
                    if (!live) return;
                    consecutiveStateErrors.current += 1;
                    if (consecutiveStateErrors.current >= MAX_CONSECUTIVE_STATE_ERRORS) {
                        setPolling(false);
                        setPollFailure(
                            failureText(failure, t("whatsapp.connectErrorTitle")),
                        );
                    }
                })
                .finally(() => {
                    stateInFlight.current = false;
                });
        }, STATE_POLL_MS);
        return () => {
            live = false;
            window.clearInterval(interval);
        };
    }, [polling, orgId, resetWaiting, t]);

    useEffect(() => {
        if (!polling) return;
        const interval = window.setInterval(() => {
            void generate(pairingNumberRef.current || undefined, true);
        }, QR_ROTATE_MS);
        return () => window.clearInterval(interval);
    }, [polling, generate]);

    useEffect(() => {
        if (step !== 3 || integration === null) return;
        if (!noAssistant && agent === null) return;
        if (livePhoneFor.current === integration.id) return;
        if (apiPhone !== "" && inbound !== null) return;
        livePhoneFor.current = integration.id;
        let live = true;
        const request =
            noAssistant || agent === null
                ? readOrgWhatsappState(orgId, integration.id)
                : readWhatsappState(orgId, agent.id, integration.id);
        request
            .then((state) => {
                if (!live) return;
                if (state.phone) setApiPhone(state.phone);
                if (state.inbound) setInbound(state.inbound);
            })
            .catch(() => {
                livePhoneFor.current = "";
            });
        return () => {
            live = false;
        };
    }, [step, noAssistant, agent, integration, orgId, apiPhone, inbound]);

    useEffect(() => {
        if (waitingSince === null) return;
        const timer = window.setTimeout(() => {
            expiredRef.current = true;
            setExpired(true);
            setPolling(false);
        }, WAIT_LIMIT_MS);
        return () => window.clearTimeout(timer);
    }, [waitingSince]);

    const disconnectAndGenerate = async () => {
        if (integration === null || replaceBusy) return;
        if (!noAssistant && agent === null) return;
        setReplaceBusy(true);
        setReplaceError("");
        try {
            await (noAssistant || agent === null
                ? disconnectOrgWhatsapp(orgId, integration.id, integration.version)
                : disconnectWhatsapp(
                      orgId,
                      agent.id,
                      integration.id,
                      integration.version,
                  ));
            const next: Integration = {
                ...integration,
                connection_state: "disconnected",
            };
            setIntegration(next);
            integrationRef.current = next;
            qrStartedFor.current = "";
            setQr(null);
            resetWaiting();
            invalidateHomeData(orgId);
            channels.home.reload();
            await generate();
        } catch (failure) {
            setReplaceError(failureText(failure, t("whatsapp.disconnectError")));
        } finally {
            setReplaceBusy(false);
        }
    };

    const verify = async () => {
        if (integration === null || stateInFlight.current) return;
        if (!noAssistant && agent === null) return;
        setPollFailure("");
        stateInFlight.current = true;
        try {
            const state = await (noAssistant || agent === null
                ? readOrgWhatsappState(orgId, integration.id)
                : readWhatsappState(orgId, agent.id, integration.id));
            consecutiveStateErrors.current = 0;
            if (state.phone) setApiPhone(state.phone);
            if (state.inbound) setInbound(state.inbound);
            setIntegration((current) =>
                current !== null && current.id === integration.id
                    ? { ...current, connection_state: state.connection_state }
                    : current,
            );
            if (state.connection_state === "connected") {
                setPolling(false);
                setQr(null);
                resetWaiting();
                goStep(3);
            } else {
                setPollFailure(t("whatsapp.qrWaiting"));
            }
        } catch (failure) {
            consecutiveStateErrors.current += 1;
            setPollFailure(failureText(failure, t("whatsapp.connectErrorTitle")));
        } finally {
            stateInFlight.current = false;
        }
    };

    const requestPairing = async () => {
        if (phone.trim() === "") return;
        const digits = phone.trim().replace(/\D/g, "");
        pairingNumberRef.current = digits;
        setPairingBusy(true);
        try {
            await generate(digits);
        } finally {
            setPairingBusy(false);
        }
    };

    const copyPairingCode = () => {
        if (pairingCode === "") return;
        try {
            void navigator.clipboard?.writeText(pairingCode).catch(() => undefined);
        } catch {
            return;
        }
    };

    const sendTest = async () => {
        const text = testDraft.trim();
        if (agent === null || integration === null) return;
        if (text === "") {
            setTestError(t("whatsapp.testEmpty"));
            return;
        }
        setSendingTest(true);
        setTestError("");
        setTestResult(null);
        const startedAt = Date.now();
        let output = "";
        let failed = "";
        try {
            const conversation = await createTestConversation(orgId, agent.id);
            await sendTestMessage(
                orgId,
                agent.id,
                conversation.id,
                { text: text, files: [] },
                {
                    onEvent: (event) => {
                        const data = eventData(event);
                        if (event.kind === "texto") {
                            output += eventText(data.delta);
                        } else if (event.kind === "fim") {
                            const final = eventText(data.text);
                            if (final !== "") output = final;
                            if (eventText(data.error) !== "") failed = eventText(data.error);
                        } else if (event.kind === "erro") {
                            failed =
                                eventText(data.message) ||
                                eventText(data.error) ||
                                t("whatsapp.testErrorTitle");
                        }
                    },
                },
            );
            if (failed !== "") {
                setTestError(failed);
                return;
            }
            const seconds = Math.max(0, (Date.now() - startedAt) / 1000);
            setTestResult({
                inbound: text,
                outbound: output,
                seconds: seconds.toFixed(1).replace(".", ","),
            });
            setTestDraft("");
        } catch (failure) {
            setTestError(failureText(failure, t("whatsapp.testErrorTitle")));
        } finally {
            setSendingTest(false);
        }
    };

    const finish = () => {
        invalidateHomeData(orgId);
        navigate(`/orgs/${encodeURIComponent(orgId)}/channels`);
    };

    const openConversations = () => {
        const query =
            effectiveDepartmentId !== ""
                ? `?department=${encodeURIComponent(effectiveDepartmentId)}`
                : "";
        navigate(`/orgs/${encodeURIComponent(orgId)}/inbox${query}`);
    };

    if (channels.home.loading && channels.home.data === null) {
        return (
            <div className="poph-ch">
                <div className="poph-ch-wiz">
                    <SofaSkeleton width={320} height={28} />
                    <SofaSkeleton width={420} height={16} />
                    <SofaSkeleton width="100%" height={56} radius="14px" />
                    <SofaSkeleton width="100%" height={420} radius="14px" />
                </div>
            </div>
        );
    }

    if (agents.length === 0 && !noAssistant) {
        return (
            <div className="poph-ch">
                <div className="poph-ch-wiz">
                    <SofaCard padding="lg">
                        <SofaEmptyState
                            icon={<IconPhone size={18} />}
                            title={t("whatsapp.noAgentsTitle")}
                            description={t("whatsapp.noAgentsText")}
                            action={
                                <div className="poph-ch-wiz__empty-actions">
                                    <SofaButton
                                        variant="primary"
                                        onClick={() =>
                                            navigate(
                                                `/orgs/${encodeURIComponent(orgId)}/agents/new`,
                                            )
                                        }
                                    >
                                        {t("whatsapp.createFirstAssistant")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="secondary"
                                        onClick={openNoAssistant}
                                    >
                                        {t("whatsapp.connectWithoutAssistant")}
                                    </SofaButton>
                                </div>
                            }
                        />
                    </SofaCard>
                </div>
            </div>
        );
    }

    if (step === 3 && integration?.connection_state !== "connected") {
        return (
            <div className="poph-ch">
                <WizardHeader
                    step={3}
                    onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/channels`)}
                />
                <WizardStepper step={3} />
                <SofaCard padding="lg">
                    <SofaBanner tone="warn" title={t("whatsapp.qrWaiting")}>
                        {t("whatsapp.qrErrorText")}
                    </SofaBanner>
                    <div className="poph-ch-wiz__guard">
                        <SofaButton variant="secondary" onClick={() => goStep(2)}>
                            {t("whatsapp.back")}
                        </SofaButton>
                    </div>
                </SofaCard>
            </div>
        );
    }

    return (
        <div className="poph-ch">
            <WizardHeader
                step={step}
                onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/channels`)}
            />
            <WizardStepper step={step} />

            <div className="poph-ch-wiz__layout">
                <div className="poph-ch-wiz__main">
                    {step === 1 && (
                        <ChooseStep
                            agents={agents}
                            selectedId={agentId}
                            channels={channels.whatsappChannels}
                            departments={activeDepartments}
                            departmentId={validDepartmentId}
                            onSelect={(id) => setAgentId(id)}
                            onDepartment={setDepartmentId}
                            onCreate={() =>
                                navigate(`/orgs/${encodeURIComponent(orgId)}/agents/new`)
                            }
                        />
                    )}

                    {step === 2 && (
                        <DeviceStep
                            preparing={preparing}
                            prepareError={prepareError}
                            qr={qr}
                            loadingQr={loadingQr}
                            qrFailure={qrFailure}
                            expired={expired}
                            pollFailure={pollFailure}
                            connected={integration?.connection_state === "connected"}
                            replaceBusy={replaceBusy}
                            replaceError={replaceError}
                            onDisconnect={() => void disconnectAndGenerate()}
                            phone={phone}
                            pairingCode={pairingCode}
                            pairingBusy={pairingBusy}
                            onPhone={setPhone}
                            onPairing={() => void requestPairing()}
                            onCopyPairing={copyPairingCode}
                            onGenerate={() => void generate()}
                            onRetry={() => void generate()}
                        />
                    )}

                    {step === 3 && (
                        <TestStep
                            agent={agent}
                            noAssistant={noAssistant}
                            department={department}
                            phone={displayPhone}
                            inbound={inbound}
                            draft={testDraft}
                            sending={sendingTest}
                            error={testError}
                            result={testResult}
                            onDraft={setTestDraft}
                            onSend={() => void sendTest()}
                            onOpenConversations={openConversations}
                        />
                    )}
                </div>

                <aside className="poph-ch-wiz__side">
                    {step === 1 && (
                        <ChooseSummary
                            agent={agent}
                            noAssistant={noAssistant}
                            department={department}
                        />
                    )}
                    {step === 2 && (
                        <DeviceSummary
                            agent={agent}
                            noAssistant={noAssistant}
                            department={department}
                            phone={displayPhone}
                        />
                    )}
                    {step === 3 && (
                        <TestSummary
                            agent={agent}
                            noAssistant={noAssistant}
                            department={department}
                            phone={displayPhone}
                        />
                    )}
                </aside>
            </div>

            <div className="poph-ch-wiz__nav">
                {step === 1 && (
                    <>
                        <SofaButton
                            variant="subtle"
                            onClick={() =>
                                navigate(`/orgs/${encodeURIComponent(orgId)}/channels`)
                            }
                        >
                            {t("whatsapp.cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            disabled={
                                noAssistant
                                    ? activeDepartments.length > 0 &&
                                      validDepartmentId === ""
                                    : agentId === ""
                            }
                            icon={<IconArrowRight size={14} />}
                            onClick={() => goStep(2)}
                        >
                            {t("whatsapp.nextDevice")}
                        </SofaButton>
                    </>
                )}
                {step === 2 && (
                    <>
                        <SofaButton
                            variant="secondary"
                            icon={<IconArrowLeft size={14} />}
                            onClick={() => goStep(1)}
                        >
                            {t("whatsapp.back")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            icon={<IconArrowRight size={14} />}
                            onClick={() => void verify()}
                        >
                            {t("whatsapp.checkConnection")}
                        </SofaButton>
                    </>
                )}
                {step === 3 && (
                    <>
                        <SofaButton
                            variant="secondary"
                            icon={<IconArrowLeft size={14} />}
                            onClick={() => goStep(2)}
                        >
                            {t("whatsapp.back")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            icon={<IconCheck size={14} />}
                            onClick={finish}
                        >
                            {t("whatsapp.finish")}
                        </SofaButton>
                    </>
                )}
            </div>

            {advanced && (
                <p className="poph-ch-wiz__advanced">
                    {t("whatsapp.connectTitle")} · {integration?.id ?? t("channels.technicalNoData")}
                </p>
            )}
        </div>
    );
}

function WizardHeader({ step, onBack }: { step: 1 | 2 | 3; onBack: () => void }) {
    const { translate: t } = useI18n();
    return (
        <>
            <header className="poph-ch-head poph-ch-head--wizard">
                <div className="poph-ch-head__texts">
                    <h1 className="poph-ch-head__title">{t("whatsapp.connectTitle")}</h1>
                    <p className="poph-ch-head__description">
                        {t("whatsapp.connectDescription")}
                    </p>
                </div>
                <SofaButton
                    variant="subtle"
                    icon={<IconArrowLeft size={14} />}
                    onClick={onBack}
                >
                    {t("whatsapp.backToChannels")}
                </SofaButton>
            </header>
            <div className="poph-ch-wiz__mobile-step">
                <SofaTag tier="quiet">{t("whatsapp.wizardStep", { step })}</SofaTag>
            </div>
        </>
    );
}

function WizardStepper({ step }: { step: 1 | 2 | 3 }) {
    const { translate: t } = useI18n();
    const labels = [t("whatsapp.stepChoose"), t("whatsapp.stepDevice"), t("whatsapp.stepTest")];
    return (
        <SofaCard padding="none" className="poph-ch-wiz__stepper">
            {labels.map((label, index) => {
                const number = index + 1;
                const done = number < step;
                const active = number === step;
                return (
                    <div key={label} className="poph-ch-wiz__step-wrap">
                        {index > 0 && (
                            <span
                                className={`poph-ch-wiz__connector ${
                                    done || active ? "poph-ch-wiz__connector--done" : ""
                                }`}
                                aria-hidden="true"
                            />
                        )}
                        <div className="poph-ch-wiz__step">
                            <span
                                className={`poph-ch-wiz__step-number ${
                                    done
                                        ? "poph-ch-wiz__step-number--done"
                                        : active
                                          ? "poph-ch-wiz__step-number--active"
                                          : ""
                                }`}
                            >
                                {done ? <IconCheck size={12} /> : number}
                            </span>
                            <span
                                className={`poph-ch-wiz__step-label ${
                                    active || done ? "poph-ch-wiz__step-label--active" : ""
                                }`}
                            >
                                {label}
                            </span>
                        </div>
                    </div>
                );
            })}
        </SofaCard>
    );
}

function ChooseStep({
    agents,
    selectedId,
    channels,
    departments,
    departmentId,
    onSelect,
    onDepartment,
    onCreate,
}: {
    agents: Agent[];
    selectedId: string;
    channels: ReturnType<typeof useChannelsData>["whatsappChannels"];
    departments: Department[];
    departmentId: string;
    onSelect: (id: string) => void;
    onDepartment: (id: string) => void;
    onCreate: () => void;
}) {
    const { translate: t } = useI18n();
    const noAssistant = selectedId === NO_ASSISTANT;
    const needsDepartment = departments.length > 0;
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__card">
            <div className="poph-ch-wiz__card-top">
                <div>
                    <h2 className="poph-ch-wiz__title">{t("whatsapp.chooseTitle")}</h2>
                    <p className="poph-ch-wiz__subtitle">{t("whatsapp.chooseDescription")}</p>
                </div>
                <SofaButton
                    variant="subtle"
                    size="sm"
                    onClick={onCreate}
                >
                    {t("whatsapp.createAssistant")}
                </SofaButton>
            </div>
            <div className="poph-ch-wiz__agents">
                {agents.map((agent) => {
                    const own = channels.filter((item) => item.agent?.id === agent.id);
                    const connection = own.find((item) => item.connected) ?? own[0];
                    const active = agent.id === selectedId;
                    return (
                        <button
                            key={agent.id}
                            type="button"
                            className={`poph-ch-wiz__agent ${active ? "poph-ch-wiz__agent--selected" : ""}`}
                            onClick={() => onSelect(agent.id)}
                            aria-pressed={active}
                        >
                            <span
                                className={`poph-ch-wiz__radio ${active ? "poph-ch-wiz__radio--selected" : ""}`}
                                aria-hidden="true"
                            >
                                {active && <span className="poph-ch-wiz__radio-dot" />}
                            </span>
                            <AgentAvatar
                                name={agent.name}
                                size={40}
                                orgId={agent.org_id}
                                agentId={agent.id}
                                avatarVersion={agent.avatar_version}
                                borderColor={agent.avatar_border_color}
                            />
                            <span className="poph-ch-wiz__agent-text">
                                <span className="poph-ch-wiz__agent-name">{agent.name}</span>
                                <span className="poph-ch-wiz__agent-meta">
                                    {agent.description || agent.slug} ·{" "}
                                    {agent.status === "active"
                                        ? t("whatsapp.active")
                                        : agent.status}
                                </span>
                            </span>
                            {connection !== undefined ? (
                                <SofaTag tier="quiet">
                                    {t("whatsapp.alreadyUses", {
                                        phone: formatPhone(connection.phone) || t("whatsapp.noPhone"),
                                    })}
                                </SofaTag>
                            ) : (
                                <SofaTag tier="strong">{t("whatsapp.noWhatsapp")}</SofaTag>
                            )}
                        </button>
                    );
                })}
                <button
                    type="button"
                    className={`poph-ch-wiz__agent poph-ch-wiz__agent--no-assistant ${
                        noAssistant ? "poph-ch-wiz__agent--selected" : ""
                    }`}
                    onClick={() => onSelect(NO_ASSISTANT)}
                    aria-pressed={noAssistant}
                >
                    <span
                        className={`poph-ch-wiz__radio ${
                            noAssistant ? "poph-ch-wiz__radio--selected" : ""
                        }`}
                        aria-hidden="true"
                    >
                        {noAssistant && <span className="poph-ch-wiz__radio-dot" />}
                    </span>
                    <span className="poph-ch-wiz__agent-icon" aria-hidden="true">
                        <IconMessage size={20} />
                    </span>
                    <span className="poph-ch-wiz__agent-text">
                        <span className="poph-ch-wiz__agent-name">
                            {t("whatsapp.noAssistantOption")}
                        </span>
                        <span className="poph-ch-wiz__agent-meta poph-ch-wiz__agent-meta--wrap">
                            {t("whatsapp.noAssistantOptionMeta")}
                        </span>
                    </span>
                </button>
            </div>
            {noAssistant && (
                <div className="poph-ch-wiz__department">
                    <SofaField
                        label={t("whatsapp.departmentLabel")}
                        required={needsDepartment}
                        error={
                            needsDepartment && departmentId === ""
                                ? t("whatsapp.departmentRequired")
                                : undefined
                        }
                        htmlFor="poph-ch-wiz-department"
                    >
                        {(control) => (
                            <SofaSelect
                                id={control.id}
                                required={control.required}
                                invalid={control.invalid}
                                aria-describedby={control.describedBy}
                                value={departmentId}
                                disabled={!needsDepartment}
                                onChange={(event) => onDepartment(event.target.value)}
                            >
                                <option value="">{t("element.none")}</option>
                                {departments.map((item) => (
                                    <option key={item.id} value={item.id}>
                                        {item.name}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                </div>
            )}
            <SofaBanner tone="info" title={t("whatsapp.chooseHint")} />
        </SofaCard>
    );
}

function DeviceStep({
    preparing,
    prepareError,
    qr,
    loadingQr,
    qrFailure,
    expired,
    pollFailure,
    connected,
    replaceBusy,
    replaceError,
    onDisconnect,
    phone,
    pairingCode,
    pairingBusy,
    onPhone,
    onPairing,
    onCopyPairing,
    onGenerate,
    onRetry,
}: {
    preparing: boolean;
    prepareError: string;
    qr: WhatsappQr | null;
    loadingQr: boolean;
    qrFailure: WhatsappFailure | null;
    expired: boolean;
    pollFailure: string;
    connected: boolean;
    replaceBusy: boolean;
    replaceError: string;
    onDisconnect: () => void;
    phone: string;
    pairingCode: string;
    pairingBusy: boolean;
    onPhone: (value: string) => void;
    onPairing: () => void;
    onCopyPairing: () => void;
    onGenerate: () => void;
    onRetry: () => void;
}) {
    const { translate: t } = useI18n();
    const source = qr?.qrcode?.base64 ? qrSource(qr.qrcode.base64) : null;
    const failed = qrFailure !== null;
    const status = connected
        ? t("whatsapp.statusConnected")
        : failed || expired
          ? t("whatsapp.qrExpiredShort")
          : t("whatsapp.qrWaiting");
    const tone = connected ? "success" : failed || expired ? "danger" : "attention";

    return (
        <SofaCard padding="lg" className="poph-ch-wiz__card">
            <div className="poph-ch-wiz__card-top">
                <h2 className="poph-ch-wiz__title">{t("whatsapp.qrTitle")}</h2>
                <SofaStatusIndicator tone={tone}>{status}</SofaStatusIndicator>
            </div>

            {connected ? (
                <>
                    <SofaBanner tone="warn" title={t("whatsapp.changeDeviceTitle")}>
                        {t("whatsapp.changeDeviceText")}
                    </SofaBanner>
                    {replaceError !== "" && (
                        <SofaBanner tone="danger" title={t("whatsapp.disconnectError")}>
                            {replaceError}
                        </SofaBanner>
                    )}
                    <div className="poph-ch-wiz__guard">
                        <SofaButton
                            variant="danger"
                            icon={<IconRefresh size={14} />}
                            loading={replaceBusy}
                            onClick={onDisconnect}
                        >
                            {t("whatsapp.disconnectAndGenerate")}
                        </SofaButton>
                    </div>
                </>
            ) : (
                <>
            {prepareError !== "" && (
                <SofaBanner tone="danger" title={t("whatsapp.prepareErrorTitle")}>
                    {prepareError}
                </SofaBanner>
            )}
            {qrFailure !== null && (
                <SofaBanner
                    tone="danger"
                    title={t("whatsapp.qrErrorTitle")}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={onRetry}>
                            {t("whatsapp.tryAgain")}
                        </SofaButton>
                    }
                >
                    <div>{t("whatsapp.qrErrorText")}</div>
                    {qrFailure.hint !== undefined && (
                        <div className="poph-ch-wiz__error-hint">{qrFailure.hint}</div>
                    )}
                </SofaBanner>
            )}
            {pollFailure !== "" && (
                <SofaBanner tone="info" title={pollFailure} />
            )}

            <div className="poph-ch-wiz__qr">
                <div className="poph-ch-wiz__qr-column">
                    <div className="poph-ch-wiz__qr-box">
                        {source !== null && !expired ? (
                            <img
                                src={source}
                                alt={t("whatsapp.qrTitle")}
                                width={168}
                                height={168}
                            />
                        ) : preparing || loadingQr ? (
                            <SofaSpinner label={t("whatsapp.qrWaiting")} />
                        ) : (
                            <div className="poph-ch-wiz__qr-overlay">
                                <IconAlertTriangle size={24} aria-hidden="true" />
                                <span className="poph-ch-wiz__qr-expired">
                                    {failed ? t("whatsapp.qrExpired") : t("whatsapp.qrExpired")}
                                </span>
                                <SofaButton
                                    variant="primary"
                                    size="sm"
                                    icon={<IconRefresh size={14} />}
                                    onClick={onGenerate}
                                >
                                    {t("whatsapp.generateNewQr")}
                                </SofaButton>
                            </div>
                        )}
                    </div>
                    {source !== null && !expired && (
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={14} />}
                            loading={loadingQr}
                            onClick={onGenerate}
                        >
                            {t("whatsapp.generateOtherQr")}
                        </SofaButton>
                    )}
                </div>
                <div className="poph-ch-wiz__instructions">
                    <p className="poph-ch-wiz__instructions-title">
                        {t("whatsapp.qrInstructionsTitle")}
                    </p>
                    <p>{t("whatsapp.qrInstruction1")}</p>
                    <p>{t("whatsapp.qrInstruction2")}</p>
                    <p>{t("whatsapp.qrInstruction3")}</p>
                    <div className="poph-ch-wiz__pairing">
                        <p className="poph-ch-wiz__pairing-title">
                            {t("whatsapp.pairingTitle")}
                        </p>
                        <div className="poph-ch-wiz__pairing-row">
                            <SofaInput
                                value={phone}
                                inputMode="numeric"
                                autoComplete="off"
                                placeholder={t("whatsapp.pairingPlaceholder")}
                                aria-label={t("whatsapp.pairingTitle")}
                                onChange={(event) => onPhone(event.target.value)}
                            />
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                loading={pairingBusy}
                                onClick={onPairing}
                            >
                                {t("whatsapp.pairingGenerate")}
                            </SofaButton>
                            {pairingCode !== "" && (
                                <>
                                    <span className="poph-ch-wiz__pairing-code">
                                        {t("whatsapp.pairingCode", { code: pairingCode })}
                                    </span>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={onCopyPairing}
                                    >
                                        {t("whatsapp.pairingCopy")}
                                    </SofaButton>
                                </>
                            )}
                        </div>
                        <p className="poph-ch-wiz__pairing-hint">
                            {t("whatsapp.pairingHint")}
                        </p>
                    </div>
                </div>
            </div>

                </>
            )}

            {!connected && <SofaBanner tone="info" title={t("whatsapp.qrInfo")} />}
        </SofaCard>
    );
}

function TestStep({
    agent,
    noAssistant,
    department,
    phone,
    inbound,
    draft,
    sending,
    error,
    result,
    onDraft,
    onSend,
    onOpenConversations,
}: {
    agent: Agent | null;
    noAssistant: boolean;
    department: string;
    phone: string;
    inbound: string | null;
    draft: string;
    sending: boolean;
    error: string;
    result: { inbound: string; outbound: string; seconds: string } | null;
    onDraft: (value: string) => void;
    onSend: () => void;
    onOpenConversations: () => void;
}) {
    const { translate: t } = useI18n();
    const shownPhone = formatPhone(phone) || t("whatsapp.noPhone");
    const shownDepartment = department || t("element.none");
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__card">
            <SofaBanner
                tone="success"
                title={t("whatsapp.connectedTitle", { phone: shownPhone })}
            >
                {noAssistant
                    ? t("whatsapp.connectedTextNoAssistant", {
                          department: shownDepartment,
                      })
                    : t("whatsapp.connectedText", { agent: agent?.name ?? "" })}
            </SofaBanner>

            {inbound === "not_configured" && (
                <SofaBanner tone="warn" title={t("whatsapp.inboundWarningTitle")}>
                    {t("whatsapp.inboundWarningText")}
                </SofaBanner>
            )}

            <div className="poph-ch-wiz__real-test">
                <h2 className="poph-ch-wiz__title">{t("whatsapp.testRealTitle")}</h2>
                <p className="poph-ch-wiz__subtitle">
                    {noAssistant
                        ? t("whatsapp.testRealTextNoAssistant", {
                              phone: shownPhone,
                              department: shownDepartment,
                          })
                        : t("whatsapp.testRealText", { phone: shownPhone })}
                </p>
                <p className="poph-ch-wiz__real-phone">
                    <span>{t("whatsapp.connectedNumber")}</span>
                    <strong>{shownPhone}</strong>
                </p>
                {noAssistant ? (
                    <div className="poph-ch-wiz__real-actions">
                        <SofaButton
                            variant="secondary"
                            icon={<IconArrowRight size={14} />}
                            onClick={onOpenConversations}
                        >
                            {t("whatsapp.openConversations")}
                        </SofaButton>
                    </div>
                ) : (
                    <p className="poph-ch-wiz__groups-note">
                        {t("whatsapp.groupsIgnoredNote")}
                    </p>
                )}
            </div>

            {!noAssistant && (
                <details className="poph-ch-wiz__simulation">
                    <summary>{t("whatsapp.testSimulationTitle")}</summary>
                    <p className="poph-ch-wiz__simulation-note">
                        {t("whatsapp.testSimulationNote")}
                    </p>

                    {error !== "" && (
                        <SofaBanner tone="danger" title={t("whatsapp.testErrorTitle")}>
                            {error}
                        </SofaBanner>
                    )}

                    {result === null ? (
                        <div className="poph-ch-wiz__testboard poph-ch-wiz__testboard--empty">
                            <span>{t("whatsapp.testEmptyHint")}</span>
                        </div>
                    ) : (
                        <div className="poph-ch-wiz__transcript">
                            <p className="poph-ch-wiz__transcript-row">
                                <strong>{shownPhone}</strong>{" "}
                                <span>“{result.inbound}”</span>
                            </p>
                            <p className="poph-ch-wiz__transcript-row">
                                <strong>{agent?.name ?? ""}</strong>{" "}
                                <span>“{result.outbound || "…"}”</span>
                            </p>
                        </div>
                    )}

                    <div className="poph-ch-wiz__send">
                        <SofaInput
                            value={draft}
                            placeholder={t("whatsapp.testPlaceholder")}
                            aria-label={t("whatsapp.testSimulationSend")}
                            onChange={(event) => onDraft(event.target.value)}
                            onKeyDown={(event) => {
                                if (event.key === "Enter") {
                                    event.preventDefault();
                                    onSend();
                                }
                            }}
                        />
                        <SofaButton
                            variant="secondary"
                            icon={<IconSend size={14} />}
                            loading={sending}
                            onClick={onSend}
                        >
                            {sending
                                ? t("whatsapp.sending")
                                : t("whatsapp.testSimulationSend")}
                        </SofaButton>
                    </div>
                </details>
            )}
        </SofaCard>
    );
}

function ChooseSummary({
    agent,
    noAssistant,
    department,
}: {
    agent: Agent | null;
    noAssistant: boolean;
    department: string;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">{t("whatsapp.summaryConnection")}</p>
            {agent !== null && (
                <>
                    <div className="poph-ch-wiz__summary-agent">
                        <AgentAvatar
                            name={agent.name}
                            size={40}
                            orgId={agent.org_id}
                            agentId={agent.id}
                            avatarVersion={agent.avatar_version}
                            borderColor={agent.avatar_border_color}
                        />
                        <div>
                            <p className="poph-ch-wiz__summary-name">{agent.name}</p>
                            <p className="poph-ch-wiz__summary-meta">
                                {department !== ""
                                    ? t("whatsapp.defaultSector", {
                                          sector: department,
                                      })
                                    : agent.slug}
                            </p>
                        </div>
                    </div>
                    <div className="poph-ch-wiz__divider" />
                    <SummaryRow
                        label={t("whatsapp.summaryDevice")}
                        value={t("whatsapp.summaryPendingDevice")}
                    />
                    <SummaryRow
                        label={t("whatsapp.summaryHistory")}
                        value={t("whatsapp.summaryNoOldMessages")}
                    />
                    <SummaryRow
                        label={t("whatsapp.summaryTest")}
                        value={t("whatsapp.summaryTestValue")}
                    />
                </>
            )}
            {noAssistant && (
                <>
                    <div className="poph-ch-wiz__summary-agent">
                        <span className="poph-ch-wiz__agent-icon" aria-hidden="true">
                            <IconMessage size={20} />
                        </span>
                        <div>
                            <p className="poph-ch-wiz__summary-name">
                                {t("whatsapp.noAssistantOption")}
                            </p>
                            <p className="poph-ch-wiz__summary-meta">
                                {department !== "" ? department : t("element.none")}
                            </p>
                        </div>
                    </div>
                    <div className="poph-ch-wiz__divider" />
                    <SummaryRow
                        label={t("whatsapp.summaryDevice")}
                        value={t("whatsapp.summaryPendingDevice")}
                    />
                    <SummaryRow
                        label={t("whatsapp.summaryHistory")}
                        value={t("whatsapp.summaryNoOldMessages")}
                    />
                    <SummaryRow
                        label={t("whatsapp.summaryTest")}
                        value={t("whatsapp.summaryTestValue")}
                    />
                </>
            )}
        </SofaCard>
    );
}

function DeviceSummary({
    agent,
    noAssistant,
    department,
    phone,
}: {
    agent: Agent | null;
    noAssistant: boolean;
    department: string;
    phone: string;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">{t("whatsapp.chosenAssistant")}</p>
            {agent !== null && (
                <div className="poph-ch-wiz__summary-agent">
                    <AgentAvatar
                        name={agent.name}
                        size={40}
                        orgId={agent.org_id}
                        agentId={agent.id}
                        avatarVersion={agent.avatar_version}
                        borderColor={agent.avatar_border_color}
                    />
                    <div>
                        <p className="poph-ch-wiz__summary-name">{agent.name}</p>
                        <p className="poph-ch-wiz__summary-meta">
                            {department !== ""
                                ? t("whatsapp.chosenAgentMeta", { sector: department })
                                : agent.slug}
                        </p>
                    </div>
                </div>
            )}
            {noAssistant && (
                <div className="poph-ch-wiz__summary-agent">
                    <span className="poph-ch-wiz__agent-icon" aria-hidden="true">
                        <IconMessage size={20} />
                    </span>
                    <div>
                        <p className="poph-ch-wiz__summary-name">
                            {t("whatsapp.noAssistantOption")}
                        </p>
                        <p className="poph-ch-wiz__summary-meta">
                            {department !== "" ? department : t("element.none")}
                        </p>
                    </div>
                </div>
            )}
            <div className="poph-ch-wiz__divider" />
            <SummaryRow
                label={t("whatsapp.summaryDevice")}
                value={formatPhone(phone) || t("whatsapp.summaryPendingDevice")}
            />
            <SofaBanner
                tone="info"
                title={t("whatsapp.oldConversationsTitle")}
            >
                {t("whatsapp.oldConversationsText")}
            </SofaBanner>
        </SofaCard>
    );
}

function TestSummary({
    agent,
    noAssistant,
    department,
    phone,
}: {
    agent: Agent | null;
    noAssistant: boolean;
    department: string;
    phone: string;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">{t("whatsapp.ready")}</p>
            <SummaryRow
                label={t("whatsapp.connectedNumber")}
                value={formatPhone(phone)}
            />
            <SummaryRow
                label={t("whatsapp.summaryAssistant")}
                value={noAssistant ? t("whatsapp.summaryNone") : (agent?.name ?? "")}
            />
            <SummaryRow
                label={t("whatsapp.summarySituation")}
                value={
                    noAssistant
                        ? t("whatsapp.summaryReceiving")
                        : t("whatsapp.summaryAnswering")
                }
            />
            <SummaryRow
                label={
                    noAssistant
                        ? t("whatsapp.departmentLabel")
                        : t("whatsapp.summarySector")
                }
                value={department || t("element.none")}
            />
        </SofaCard>
    );
}

function SummaryRow({ label, value }: { label: string; value: string }) {
    return (
        <div className="poph-ch-wiz__summary-row">
            <span>{label}</span>
            <strong>{value}</strong>
        </div>
    );
}

export const CONNECT_STEP_QUERY = STEP_QUERY;
