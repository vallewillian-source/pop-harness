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
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
    SofaEmptyState,
    SofaField,
    SofaInput,
    SofaSearchField,
    SofaSelect,
    SofaSkeleton,
    SofaSpinner,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { personNameFallback } from "../../api/people";
import { normaliseSearch } from "../../components/search";
import type { Person } from "../../extensions/registry";
import { usePeople } from "../../hooks/usePeople";
import {
    KIND_WHATSAPP,
    createOrgIntegration,
    deleteOrgIntegration,
    disconnectOrgWhatsapp,
    explainWhatsappFailure,
    generateOrgWhatsappQr,
    getOrgIntegration,
    listOrgIntegrations,
    qrSource,
    readOrgWhatsappState,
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
import { useChannelsData, whatsappPhone } from "../../components/channels/channelData";
import { useConsoleMode } from "../../components/shell/mode";
import { invalidateHomeData } from "../../components/shell/homeData";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { Agent } from "../../api/agents";
import { AgentAvatar } from "../../components/agents/AgentAvatar";
import { findConnectedNumberConflict } from "./whatsappNumber";
import "../../styles/channels.css";

const STEP_QUERY = "passo";
const AGENT_QUERY = "agente";
const OWNER_QUERY = "owner";
const DEPARTMENT_QUERY = "department";
const INTEGRATION_QUERY = "integration";
const FROM_QUERY = "from";
const FROM_TEAM = "team";
const NO_ASSISTANT = "none";
const MEMBERS_SEARCH_THRESHOLD = 6;
const STATE_POLL_MS = 4_000;
const QR_ROTATE_MS = 20_000;
const WAIT_LIMIT_MS = 180_000;
const MAX_CONSECUTIVE_STATE_ERRORS = 3;

type NumberConflict = {
    integrationId: string;
    phone: string;
    agentId: string | null;
    agentName: string | null;
    ownerActorId: string | null;
};

function resolveMemberName(actorId: string, people: Person[]): string {
    const found = people.find((person) => person.actorId === actorId);
    const name = found?.name.trim() ?? "";
    return name !== "" ? name : personNameFallback(actorId);
}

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
    const { people, loading: peopleLoading } = usePeople(orgId);
    const [params, setParams] = useSearchParams();

    const allAgents = useMemo(
        () => channels.home.data?.agents ?? [],
        [channels.home.data],
    );
    const agents = useMemo(
        () => allAgents.filter((agent) => agent.status === "active"),
        [allAgents],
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
    const fromTeam = params.get(FROM_QUERY) === FROM_TEAM;
    const queryAgent = params.get(AGENT_QUERY) ?? "";
    const queryOwner = (params.get(OWNER_QUERY) ?? "").trim();
    const queryDepartment = params.get(DEPARTMENT_QUERY) ?? "";
    const urlIntegrationId = params.get(INTEGRATION_QUERY) ?? "";
    const [agentId, setAgentId] = useState(queryAgent);
    const [ownerActorId, setOwnerActorId] = useState(queryOwner);
    const [departmentId, setDepartmentId] = useState(queryDepartment);
    const [integration, setIntegration] = useState<Integration | null>(null);
    const [prepareError, setPrepareError] = useState("");
    const [preparing, setPreparing] = useState(false);
    const preparingKey = useRef("");
    const qrStartedFor = useRef("");
    const qrInFlight = useRef(false);
    const stateInFlight = useRef(false);
    const liveCheckedFor = useRef("");
    const urlAdoptedFor = useRef("");
    const urlFetchFor = useRef("");
    const liveCheckingRef = useRef(false);
    const consecutiveStateErrors = useRef(0);
    const [liveChecking, setLiveChecking] = useState(false);
    const [waitingSince, setWaitingSince] = useState<number | null>(null);
    const waitingSinceRef = useRef<number | null>(null);
    const expiredRef = useRef(false);
    const integrationRef = useRef<Integration | null>(null);
    const goStepRef = useRef<(next: 1 | 2 | 3) => void>(() => undefined);
    const reloadHomeRef = useRef<() => void>(() => undefined);
    const mountedRef = useRef(true);
    const createdIdsRef = useRef<Set<string>>(new Set());
    const everConnectedRef = useRef<Set<string>>(new Set());
    const conflictRef = useRef<NumberConflict | null>(null);
    const homeDataRef = useRef(channels.home.data);
    const seenOwnerParamRef = useRef(queryOwner);
    homeDataRef.current = channels.home.data;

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
    const [conflict, setConflict] = useState<NumberConflict | null>(null);
    const [conflictBusy, setConflictBusy] = useState(false);
    const [conflictError, setConflictError] = useState("");
    const [discardOpen, setDiscardOpen] = useState(false);
    const [discarding, setDiscarding] = useState(false);
    const [discardError, setDiscardError] = useState("");

    const [testDraft, setTestDraft] = useState("");
    const [sendingTest, setSendingTest] = useState(false);
    const [testError, setTestError] = useState("");
    const [testResult, setTestResult] = useState<{
        inbound: string;
        outbound: string;
        seconds: string;
    } | null>(null);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
        };
    }, []);

    useEffect(() => {
        if (urlIntegrationId !== "") return;
        if (ownerActorId !== "" || queryOwner !== "") return;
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
    }, [agents, agentId, ownerActorId, queryAgent, queryOwner, urlIntegrationId]);

    useEffect(() => {
        if (step === 1) preparingKey.current = "";
    }, [step]);

    const urlEntry = useMemo(
        () =>
            urlIntegrationId === ""
                ? null
                : (channels.whatsappChannels.find(
                      (connection) => connection.integration.id === urlIntegrationId,
                  ) ?? null),
        [channels.whatsappChannels, urlIntegrationId],
    );

    const authority = useMemo<Integration | null>(() => {
        if (urlIntegrationId !== "") {
            if (integration !== null && integration.id === urlIntegrationId) return integration;
            return urlEntry?.integration ?? null;
        }
        return integration;
    }, [integration, urlEntry, urlIntegrationId]);

    useEffect(() => {
        if (urlIntegrationId === "") return;
        if (urlEntry === null) return;
        if (integration !== null && integration.id === urlIntegrationId) return;
        if (urlAdoptedFor.current === urlIntegrationId) return;
        urlAdoptedFor.current = urlIntegrationId;
        setIntegration(urlEntry.integration);
    }, [integration, urlEntry, urlIntegrationId]);

    useEffect(() => {
        if (urlIntegrationId === "") return;
        if (urlEntry !== null) return;
        if (channels.home.loading || channels.home.data === null) return;
        if (integration !== null && integration.id === urlIntegrationId) return;
        if (urlFetchFor.current === urlIntegrationId) return;
        urlFetchFor.current = urlIntegrationId;
        getOrgIntegration(orgId, urlIntegrationId)
            .then((found) => {
                if (!mountedRef.current) return;
                urlAdoptedFor.current = urlIntegrationId;
                setIntegration(found);
                setPrepareError("");
            })
            .catch((failure: unknown) => {
                if (!mountedRef.current) return;
                setPrepareError(failureText(failure, t("whatsapp.prepareErrorTitle")));
            });
    }, [
        channels.home.data,
        channels.home.loading,
        integration,
        orgId,
        t,
        urlEntry,
        urlIntegrationId,
    ]);

    const authorityDepartmentId = useMemo(() => {
        if (authority === null) return "";
        const raw = authority.configuration?.["department_id"];
        return typeof raw === "string" ? raw.trim() : "";
    }, [authority]);

    const authorityAgent = useMemo(() => {
        if (authority === null || authority.agent_id === null) return null;
        return allAgents.find((agent) => agent.id === authority.agent_id) ?? null;
    }, [allAgents, authority]);

    const orgIntegrations = useMemo(
        () => channels.home.data?.integrations ?? [],
        [channels.home.data],
    );
    const authorityOwnerActorId =
        typeof authority?.owner_actor_id === "string"
            ? authority.owner_actor_id.trim()
            : "";
    const effectiveOwnerActorId =
        authority !== null ? authorityOwnerActorId : ownerActorId;
    const memberSelected = effectiveOwnerActorId !== "";
    const selectedMember = useMemo<Person | null>(() => {
        if (!memberSelected) return null;
        const found = people.find(
            (person) => person.actorId === effectiveOwnerActorId,
        );
        if (found !== undefined && found.name.trim() !== "") return found;
        return {
            actorId: effectiveOwnerActorId,
            name: personNameFallback(effectiveOwnerActorId),
        };
    }, [effectiveOwnerActorId, memberSelected, people]);
    const validDepartmentId = activeDepartments.some((item) => item.id === departmentId)
        ? departmentId
        : "";
    const effectiveNoAssistant =
        authority !== null
            ? authority.agent_id === null && authorityOwnerActorId === ""
            : agentId === NO_ASSISTANT && ownerActorId === "";
    const selectedAgent = useMemo(
        () =>
            memberSelected
                ? null
                : (agents.find((item) => item.id === agentId) ?? null),
        [agentId, agents, memberSelected],
    );
    const effectiveAgent = authority !== null ? authorityAgent : selectedAgent;
    const effectiveDepartmentId = memberSelected
        ? ""
        : authority !== null
          ? authorityDepartmentId !== ""
              ? authorityDepartmentId
              : validDepartmentId
          : validDepartmentId;
    const noAssistant = effectiveNoAssistant;
    const agent = effectiveAgent;
    const departmentName = useMemo(() => {
        if (effectiveDepartmentId === "") return "";
        return departments.find((item) => item.id === effectiveDepartmentId)?.name ?? "";
    }, [departments, effectiveDepartmentId]);
    const agentDepartment = useMemo(() => {
        const id = effectiveAgent?.default_department_id;
        if (!id) return "";
        return departments.find((item) => item.id === id)?.name ?? "";
    }, [departments, effectiveAgent]);
    const department = memberSelected
        ? ""
        : noAssistant
          ? departmentName
          : agentDepartment;

    useEffect(() => {
        if (urlIntegrationId !== "") return;
        if (agentId !== NO_ASSISTANT) return;
        if (validDepartmentId !== "") return;
        if (activeDepartments.length === 1 && activeDepartments[0] !== undefined) {
            setDepartmentId(activeDepartments[0].id);
        }
    }, [activeDepartments, agentId, urlIntegrationId, validDepartmentId]);

    const connectedPhone = authority !== null ? whatsappPhone(authority) : "";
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

    useEffect(() => {
        if (seenOwnerParamRef.current === queryOwner) return;
        seenOwnerParamRef.current = queryOwner;
        if (urlIntegrationId !== "") return;
        if (queryOwner === "") {
            setOwnerActorId("");
            return;
        }
        setOwnerActorId(queryOwner);
        setAgentId("");
        setDepartmentId("");
    }, [queryOwner, urlIntegrationId]);

    useEffect(() => {
        if (urlIntegrationId !== "") return;
        if (ownerActorId === "") return;
        if (peopleLoading) return;
        if (channels.home.data === null && channels.home.loading) return;
        const knownInPeople = people.some((person) => person.actorId === ownerActorId);
        const knownInOrg = orgIntegrations.some(
            (item) => item.owner_actor_id === ownerActorId,
        );
        if (knownInPeople || knownInOrg) return;
        setOwnerActorId("");
        setAgentId("");
        if (queryOwner === ownerActorId) {
            updateParams((next) => {
                next.delete(OWNER_QUERY);
            }, true);
        }
    }, [
        channels.home.data,
        channels.home.loading,
        orgIntegrations,
        ownerActorId,
        people,
        peopleLoading,
        queryOwner,
        updateParams,
        urlIntegrationId,
    ]);

    const goStep = useCallback(
        (next: 1 | 2 | 3) => {
            updateParams((newParams) => {
                newParams.set(STEP_QUERY, String(next));
                if (authority !== null) {
                    newParams.set(INTEGRATION_QUERY, authority.id);
                    return;
                }
                if (urlIntegrationId !== "") {
                    newParams.set(INTEGRATION_QUERY, urlIntegrationId);
                    return;
                }
                if (memberSelected) {
                    newParams.set(OWNER_QUERY, effectiveOwnerActorId);
                    newParams.delete(AGENT_QUERY);
                    newParams.delete(DEPARTMENT_QUERY);
                } else if (effectiveNoAssistant) {
                    newParams.set(AGENT_QUERY, NO_ASSISTANT);
                    newParams.delete(OWNER_QUERY);
                    if (validDepartmentId !== "") {
                        newParams.set(DEPARTMENT_QUERY, validDepartmentId);
                    } else {
                        newParams.delete(DEPARTMENT_QUERY);
                    }
                } else if (effectiveAgent !== null) {
                    newParams.set(AGENT_QUERY, effectiveAgent.id);
                    newParams.delete(OWNER_QUERY);
                    newParams.delete(DEPARTMENT_QUERY);
                }
            });
        },
        [
            authority,
            effectiveAgent,
            effectiveNoAssistant,
            effectiveOwnerActorId,
            memberSelected,
            updateParams,
            urlIntegrationId,
            validDepartmentId,
        ],
    );

    const openNoAssistant = () => {
        setOwnerActorId("");
        setAgentId(NO_ASSISTANT);
        setDepartmentId("");
        updateParams((next) => {
            next.set(AGENT_QUERY, NO_ASSISTANT);
            next.delete(OWNER_QUERY);
            next.delete(STEP_QUERY);
            next.delete(DEPARTMENT_QUERY);
            next.delete(INTEGRATION_QUERY);
        });
    };

    const selectAssistant = (id: string) => {
        setOwnerActorId("");
        setAgentId(id);
        updateParams((next) => {
            next.set(AGENT_QUERY, id);
            next.delete(OWNER_QUERY);
            next.delete(DEPARTMENT_QUERY);
        });
    };

    const selectOwner = (actorId: string) => {
        setOwnerActorId(actorId);
        setAgentId("");
        setDepartmentId("");
        updateParams((next) => {
            next.set(OWNER_QUERY, actorId);
            next.delete(AGENT_QUERY);
            next.delete(DEPARTMENT_QUERY);
        });
    };

    integrationRef.current = authority;
    goStepRef.current = goStep;
    reloadHomeRef.current = channels.home.reload;

    const applyConflict = useCallback((next: NumberConflict | null) => {
        conflictRef.current = next;
        setConflict(next);
    }, []);

    const checkConflict = useCallback(
        async (
            integrationId: string,
            rawPhone: string | null | undefined,
        ): Promise<NumberConflict | null> => {
            const loaded = homeDataRef.current?.integrations ?? [];
            let integrations = loaded;
            try {
                integrations = await listOrgIntegrations(orgId);
            } catch {
                integrations = loaded;
            }
            const holder = findConnectedNumberConflict(
                integrations,
                integrationId,
                rawPhone,
            );
            if (holder === null) return null;
            const holderAgents = homeDataRef.current?.agents ?? [];
            const holderAgent =
                holder.agent_id === null || holder.agent_id === undefined
                    ? null
                    : (holderAgents.find((candidate) => candidate.id === holder.agent_id) ??
                      null);
            const holderOwnerRaw = holder.owner_actor_id;
            const holderOwnerActorId =
                typeof holderOwnerRaw === "string" && holderOwnerRaw.trim() !== ""
                    ? holderOwnerRaw.trim()
                    : null;
            return {
                integrationId: holder.id,
                phone: rawPhone ?? "",
                agentId: holder.agent_id ?? null,
                agentName: holderAgent?.name ?? null,
                ownerActorId: holderOwnerActorId,
            };
        },
        [orgId],
    );

    useEffect(() => {
        if (step !== 2) return;
        if (urlIntegrationId === "") return;
        if (authority === null) return;
        if (authority.id !== urlIntegrationId) return;
        if (createdIdsRef.current.has(authority.id)) return;
        if (liveCheckedFor.current === authority.id) return;
        liveCheckedFor.current = authority.id;
        liveCheckingRef.current = true;
        setLiveChecking(true);
        stateInFlight.current = true;
        const integrationId = authority.id;
        const run = async () => {
            try {
                const state = await readOrgWhatsappState(orgId, integrationId);
                if (!mountedRef.current) return;
                const connected = state.connection_state === "connected";
                let conflictInfo: NumberConflict | null = null;
                if (connected && !replacing) {
                    conflictInfo = await checkConflict(
                        integrationId,
                        state.phone ?? whatsappPhone(authority),
                    );
                    if (!mountedRef.current) return;
                }
                if (state.phone) setApiPhone(state.phone);
                if (state.inbound) setInbound(state.inbound);
                setIntegration((current) =>
                    current !== null && current.id === integrationId
                        ? { ...current, connection_state: state.connection_state }
                        : current,
                );
                if (connected) {
                    everConnectedRef.current.add(integrationId);
                    if (!replacing) {
                        if (conflictInfo !== null) {
                            applyConflict(conflictInfo);
                            setPolling(false);
                            setQr(null);
                            return;
                        }
                        goStepRef.current(3);
                    }
                }
            } catch {
                if (!mountedRef.current) return;
                setIntegration((current) =>
                    current !== null && current.id === integrationId
                        ? { ...current, connection_state: "disconnected" }
                        : current,
                );
            } finally {
                stateInFlight.current = false;
                liveCheckingRef.current = false;
                if (mountedRef.current) setLiveChecking(false);
            }
        };
        void run();
    }, [
        applyConflict,
        authority,
        checkConflict,
        orgId,
        replacing,
        step,
        urlIntegrationId,
    ]);

    useEffect(() => {
        if (step !== 2) return;
        if (urlIntegrationId !== "") return;
        if (integration !== null) return;
        if (channels.home.data === null) return;
        if (memberSelected) {
            const ownerKnown =
                people.some((person) => person.actorId === effectiveOwnerActorId) ||
                orgIntegrations.some(
                    (item) => item.owner_actor_id === effectiveOwnerActorId,
                );
            if (!ownerKnown) return;
            const key = `${orgId}:owner:${effectiveOwnerActorId}`;
            if (preparingKey.current === key) return;
            preparingKey.current = key;
            setPreparing(true);
            setPrepareError("");
            createOrgIntegration(orgId, {
                kind: KIND_WHATSAPP,
                status: "active",
                owner_actor_id: effectiveOwnerActorId,
                configuration: {},
            })
                .then((created) => {
                    if (!mountedRef.current) return;
                    createdIdsRef.current.add(created.id);
                    urlAdoptedFor.current = created.id;
                    setIntegration(created);
                    updateParams((next) => {
                        next.set(OWNER_QUERY, effectiveOwnerActorId);
                        next.delete(AGENT_QUERY);
                        next.delete(DEPARTMENT_QUERY);
                        next.set(INTEGRATION_QUERY, created.id);
                        next.set(STEP_QUERY, "2");
                    }, true);
                    invalidateHomeData(orgId);
                    reloadHomeRef.current();
                })
                .catch((failure: unknown) => {
                    if (!mountedRef.current) return;
                    preparingKey.current = "";
                    setPrepareError(failureText(failure, t("whatsapp.prepareErrorTitle")));
                })
                .finally(() => {
                    if (mountedRef.current) setPreparing(false);
                });
            return;
        }
        if (effectiveNoAssistant) {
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
                    if (!mountedRef.current) return;
                    createdIdsRef.current.add(created.id);
                    urlAdoptedFor.current = created.id;
                    setIntegration(created);
                    updateParams((next) => {
                        next.set(AGENT_QUERY, NO_ASSISTANT);
                        next.delete(OWNER_QUERY);
                        if (validDepartmentId !== "") {
                            next.set(DEPARTMENT_QUERY, validDepartmentId);
                        }
                        next.set(INTEGRATION_QUERY, created.id);
                        next.set(STEP_QUERY, "2");
                    }, true);
                    invalidateHomeData(orgId);
                    reloadHomeRef.current();
                })
                .catch((failure: unknown) => {
                    if (!mountedRef.current) return;
                    preparingKey.current = "";
                    setPrepareError(
                        failure instanceof ApiError &&
                            failure["code"] === "department_required"
                            ? t("whatsapp.departmentRequired")
                            : failureText(failure, t("whatsapp.prepareErrorTitle")),
                    );
                })
                .finally(() => {
                    if (mountedRef.current) setPreparing(false);
                });
            return;
        }
        if (effectiveAgent === null) return;
        const key = `${orgId}:${effectiveAgent.id}`;
        if (preparingKey.current === key) return;
        preparingKey.current = key;
        setPreparing(true);
        setPrepareError("");
        createOrgIntegration(orgId, {
            kind: KIND_WHATSAPP,
            status: "active",
            agent_id: effectiveAgent.id,
        })
            .then((created) => {
                if (!mountedRef.current) return;
                createdIdsRef.current.add(created.id);
                urlAdoptedFor.current = created.id;
                setIntegration(created);
                updateParams((next) => {
                    next.set(AGENT_QUERY, effectiveAgent.id);
                    next.delete(OWNER_QUERY);
                    next.delete(DEPARTMENT_QUERY);
                    next.set(INTEGRATION_QUERY, created.id);
                    next.set(STEP_QUERY, "2");
                }, true);
                invalidateHomeData(orgId);
                reloadHomeRef.current();
            })
            .catch((failure: unknown) => {
                if (!mountedRef.current) return;
                preparingKey.current = "";
                setPrepareError(failureText(failure, t("whatsapp.prepareErrorTitle")));
            })
            .finally(() => {
                if (mountedRef.current) setPreparing(false);
            });
    }, [
        channels.home.data,
        effectiveAgent,
        effectiveNoAssistant,
        effectiveOwnerActorId,
        integration,
        memberSelected,
        orgId,
        orgIntegrations,
        people,
        step,
        t,
        updateParams,
        urlIntegrationId,
        validDepartmentId,
    ]);

    const resetWaiting = useCallback(() => {
        waitingSinceRef.current = null;
        setWaitingSince(null);
    }, []);

    const generate = useCallback(
        async (number?: string, refresh = false) => {
            if (qrInFlight.current) return;
            if (conflictRef.current !== null) return;
            const currentIntegration = integrationRef.current;
            if (currentIntegration === null) return;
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
                const response = await generateOrgWhatsappQr(
                    orgId,
                    currentIntegration.id,
                    currentIntegration.version,
                    number,
                );
                if (!mountedRef.current) return;
                setQr(response);
                if (response.phone) setApiPhone(response.phone);
                if (response.inbound) setInbound(response.inbound);
                setQrFailure(null);
                const connected =
                    response.connection_state === "connected" || response.state === "open";
                if (connected) {
                    let rawPhone = response.phone ?? "";
                    if (rawPhone === "") {
                        try {
                            const state = await readOrgWhatsappState(
                                orgId,
                                currentIntegration.id,
                            );
                            if (!mountedRef.current) return;
                            if (state.phone) {
                                rawPhone = state.phone;
                                setApiPhone(state.phone);
                            }
                            if (state.inbound) setInbound(state.inbound);
                        } catch {
                            rawPhone = "";
                        }
                    }
                    const conflictInfo = await checkConflict(
                        currentIntegration.id,
                        rawPhone || whatsappPhone(currentIntegration),
                    );
                    if (!mountedRef.current) return;
                    everConnectedRef.current.add(currentIntegration.id);
                    setIntegration((current) =>
                        current !== null && current.id === currentIntegration.id
                            ? { ...current, connection_state: "connected" }
                            : current,
                    );
                    setPolling(false);
                    setPollFailure("");
                    resetWaiting();
                    if (conflictInfo !== null) {
                        setQr(null);
                        setConflict(conflictInfo);
                        conflictRef.current = conflictInfo;
                        return;
                    }
                    goStepRef.current(3);
                } else {
                    setIntegration((current) =>
                        current !== null && current.id === currentIntegration.id
                            ? { ...current, connection_state: response.connection_state }
                            : current,
                    );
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
                if (!mountedRef.current) return;
                if (!refresh) {
                    setPolling(false);
                    setQrFailure(explainWhatsappFailure(failure));
                }
            } finally {
                qrInFlight.current = false;
                if (mountedRef.current && !refresh) setLoadingQr(false);
            }
        },
        [checkConflict, orgId, resetWaiting],
    );

    useEffect(() => {
        if (step !== 2 || authority === null) return;
        if (conflict !== null) return;
        if (authority.connection_state === "connected") return;
        if (liveChecking || liveCheckingRef.current) return;
        if (qr !== null || loadingQr) return;
        if (qrStartedFor.current === authority.id) return;
        if (
            urlIntegrationId !== "" &&
            !createdIdsRef.current.has(authority.id) &&
            liveCheckedFor.current !== authority.id
        ) {
            return;
        }
        qrStartedFor.current = authority.id;
        void generate();
    }, [
        authority,
        conflict,
        generate,
        liveChecking,
        loadingQr,
        qr,
        step,
        urlIntegrationId,
    ]);

    useEffect(() => {
        if (!polling) return;
        let live = true;
        const interval = window.setInterval(() => {
            if (stateInFlight.current) return;
            if (conflictRef.current !== null) return;
            const currentIntegration = integrationRef.current;
            if (currentIntegration === null) return;
            stateInFlight.current = true;
            const run = async () => {
                try {
                    const state = await readOrgWhatsappState(
                        orgId,
                        currentIntegration.id,
                    );
                    if (!live) return;
                    consecutiveStateErrors.current = 0;
                    const connected = state.connection_state === "connected";
                    let conflictInfo: NumberConflict | null = null;
                    if (connected) {
                        conflictInfo = await checkConflict(
                            currentIntegration.id,
                            state.phone ?? whatsappPhone(currentIntegration),
                        );
                        if (!live) return;
                    }
                    if (state.phone) setApiPhone(state.phone);
                    if (state.inbound) setInbound(state.inbound);
                    setIntegration((current) =>
                        current !== null && current.id === currentIntegration.id
                            ? { ...current, connection_state: state.connection_state }
                            : current,
                    );
                    if (connected) {
                        everConnectedRef.current.add(currentIntegration.id);
                        setPolling(false);
                        setQr(null);
                        setPollFailure("");
                        resetWaiting();
                        invalidateHomeData(orgId);
                        reloadHomeRef.current();
                        if (conflictInfo !== null) {
                            applyConflict(conflictInfo);
                            return;
                        }
                        goStepRef.current(3);
                    }
                } catch (failure: unknown) {
                    if (!live) return;
                    consecutiveStateErrors.current += 1;
                    if (consecutiveStateErrors.current >= MAX_CONSECUTIVE_STATE_ERRORS) {
                        setPolling(false);
                        setPollFailure(
                            failureText(failure, t("whatsapp.connectErrorTitle")),
                        );
                    }
                } finally {
                    stateInFlight.current = false;
                }
            };
            void run();
        }, STATE_POLL_MS);
        return () => {
            live = false;
            window.clearInterval(interval);
        };
    }, [applyConflict, checkConflict, orgId, polling, resetWaiting, t]);

    useEffect(() => {
        if (!polling) return;
        const interval = window.setInterval(() => {
            void generate(pairingNumberRef.current || undefined, true);
        }, QR_ROTATE_MS);
        return () => window.clearInterval(interval);
    }, [polling, generate]);

    useEffect(() => {
        if (step !== 3 || authority === null) return;
        if (livePhoneFor.current === authority.id) return;
        if (apiPhone !== "" && inbound !== null) return;
        livePhoneFor.current = authority.id;
        const integrationId = authority.id;
        readOrgWhatsappState(orgId, integrationId)
            .then((state) => {
                if (!mountedRef.current) return;
                if (state.phone) setApiPhone(state.phone);
                if (state.inbound) setInbound(state.inbound);
            })
            .catch(() => {
                livePhoneFor.current = "";
            });
    }, [apiPhone, authority, inbound, orgId, step]);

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
        if (authority === null || replaceBusy) return;
        setReplaceBusy(true);
        setReplaceError("");
        try {
            await disconnectOrgWhatsapp(orgId, authority.id, authority.version);
            const next: Integration = {
                ...authority,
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
        const current = integrationRef.current;
        if (current === null || stateInFlight.current) return;
        setPollFailure("");
        stateInFlight.current = true;
        try {
            const state = await readOrgWhatsappState(orgId, current.id);
            if (!mountedRef.current) return;
            consecutiveStateErrors.current = 0;
            const connected = state.connection_state === "connected";
            let conflictInfo: NumberConflict | null = null;
            if (connected) {
                conflictInfo = await checkConflict(
                    current.id,
                    state.phone ?? whatsappPhone(current),
                );
                if (!mountedRef.current) return;
            }
            if (state.phone) setApiPhone(state.phone);
            if (state.inbound) setInbound(state.inbound);
            setIntegration((previous) =>
                previous !== null && previous.id === current.id
                    ? { ...previous, connection_state: state.connection_state }
                    : previous,
            );
            if (connected) {
                everConnectedRef.current.add(current.id);
                setPolling(false);
                setQr(null);
                resetWaiting();
                if (conflictInfo !== null) {
                    setConflict(conflictInfo);
                    conflictRef.current = conflictInfo;
                } else {
                    goStep(3);
                }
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
        if (agent === null || authority === null) return;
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

    const channelsPath = `/orgs/${encodeURIComponent(orgId)}/channels`;
    const teamPath = `/orgs/${encodeURIComponent(orgId)}/users`;
    const returnPath = fromTeam ? teamPath : channelsPath;
    const conflictChannel =
        conflict === null
            ? ""
            : conflict.ownerActorId !== null
              ? t("whatsapp.conflictMember", {
                    name: resolveMemberName(conflict.ownerActorId, people),
                })
              : (conflict.agentName ?? t("channels.noAssistant"));

    const goToChannels = () => {
        invalidateHomeData(orgId);
        reloadHomeRef.current();
        navigate(channelsPath);
    };

    const finish = () => {
        invalidateHomeData(orgId);
        navigate(returnPath);
    };

    const openConversations = () => {
        if (memberSelected) {
            navigate(`/orgs/${encodeURIComponent(orgId)}/inbox?scope=mine`);
            return;
        }
        const query =
            effectiveDepartmentId !== ""
                ? `?department=${encodeURIComponent(effectiveDepartmentId)}`
                : "";
        navigate(`/orgs/${encodeURIComponent(orgId)}/inbox${query}`);
    };

    const currentDiscardable =
        authority !== null &&
        createdIdsRef.current.has(authority.id) &&
        !everConnectedRef.current.has(authority.id) &&
        authority.connection_state !== "connected";

    const attemptLeave = () => {
        if (currentDiscardable) {
            setDiscardError("");
            setDiscardOpen(true);
            return;
        }
        navigate(returnPath);
    };

    const attemptStepBack = () => {
        if (currentDiscardable) {
            setDiscardError("");
            setDiscardOpen(true);
            return;
        }
        goStep(1);
    };

    const confirmDiscard = async () => {
        if (authority === null || discarding) return;
        setDiscarding(true);
        setDiscardError("");
        try {
            await deleteOrgIntegration(orgId, authority.id);
            if (!mountedRef.current) return;
            setDiscardOpen(false);
            invalidateHomeData(orgId);
            reloadHomeRef.current();
            navigate(returnPath);
        } catch (failure) {
            if (!mountedRef.current) return;
            setDiscardError(failureText(failure, t("whatsapp.discardError")));
        } finally {
            if (mountedRef.current) setDiscarding(false);
        }
    };

    const disconnectDuplicate = async () => {
        if (authority === null || conflict === null || conflictBusy) return;
        setConflictBusy(true);
        setConflictError("");
        try {
            if (createdIdsRef.current.has(authority.id)) {
                await deleteOrgIntegration(orgId, authority.id);
            } else {
                await disconnectOrgWhatsapp(orgId, authority.id, authority.version);
            }
            if (!mountedRef.current) return;
            invalidateHomeData(orgId);
            reloadHomeRef.current();
            navigate(channelsPath);
        } catch (failure) {
            if (!mountedRef.current) return;
            setConflictError(failureText(failure, t("whatsapp.disconnectError")));
        } finally {
            if (mountedRef.current) setConflictBusy(false);
        }
    };

    if (
        (channels.home.loading && channels.home.data === null) ||
        (urlIntegrationId !== "" && authority === null && prepareError === "")
    ) {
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

    if (urlIntegrationId !== "" && authority === null && prepareError !== "") {
        return (
            <div className="poph-ch">
                <WizardHeader
                    step={step}
                    fromTeam={fromTeam}
                    onBack={() => navigate(returnPath)}
                />
                <SofaCard padding="lg">
                    <SofaBanner tone="danger" title={t("whatsapp.prepareErrorTitle")}>
                        {prepareError}
                    </SofaBanner>
                </SofaCard>
            </div>
        );
    }

    if (
        agents.length === 0 &&
        people.length === 0 &&
        !peopleLoading &&
        !noAssistant &&
        !memberSelected &&
        authority === null
    ) {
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

    if (step === 3 && authority?.connection_state !== "connected") {
        return (
            <div className="poph-ch">
                <WizardHeader step={3} fromTeam={fromTeam} onBack={attemptLeave} />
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
            <WizardHeader step={step} fromTeam={fromTeam} onBack={attemptLeave} />
            <WizardStepper step={step} />

            <div className="poph-ch-wiz__layout">
                <div className="poph-ch-wiz__main">
                    {step === 1 && (
                        <ChooseStep
                            agents={agents}
                            selectedId={agentId}
                            people={people}
                            selectedOwnerId={effectiveOwnerActorId}
                            channels={channels.whatsappChannels}
                            departments={activeDepartments}
                            departmentId={validDepartmentId}
                            locked={
                                authority !== null
                                    ? {
                                          agent: authorityAgent,
                                          member: selectedMember,
                                          noAssistant: effectiveNoAssistant,
                                          department: department,
                                          departmentId: effectiveDepartmentId,
                                      }
                                    : null
                            }
                            onSelect={selectAssistant}
                            onSelectOwner={selectOwner}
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
                            connected={authority?.connection_state === "connected"}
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
                            conflict={conflict}
                            conflictChannel={conflictChannel}
                            conflictBusy={conflictBusy}
                            conflictError={conflictError}
                            onDisconnectConflict={() => void disconnectDuplicate()}
                            onGoToChannels={goToChannels}
                        />
                    )}

                    {step === 3 && (
                        <TestStep
                            agent={agent}
                            member={selectedMember}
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
                            member={selectedMember}
                            noAssistant={noAssistant}
                            department={department}
                        />
                    )}
                    {step === 2 && (
                        <DeviceSummary
                            agent={agent}
                            member={selectedMember}
                            noAssistant={noAssistant}
                            department={department}
                            phone={displayPhone}
                        />
                    )}
                    {step === 3 && (
                        <TestSummary
                            agent={agent}
                            member={selectedMember}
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
                        <SofaButton variant="subtle" onClick={attemptLeave}>
                            {t("whatsapp.cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            disabled={
                                authority !== null
                                    ? false
                                    : memberSelected
                                      ? false
                                      : noAssistant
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
                            onClick={attemptStepBack}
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
                            {fromTeam
                                ? t("whatsapp.finishToTeam")
                                : t("whatsapp.finish")}
                        </SofaButton>
                    </>
                )}
            </div>

            {advanced && (
                <p className="poph-ch-wiz__advanced">
                    {t("whatsapp.connectTitle")} ·{" "}
                    {authority?.id ?? t("channels.technicalNoData")}
                </p>
            )}

            <SofaConfirmDialog
                open={discardOpen}
                onOpenChange={(open) => {
                    if (!open) {
                        setDiscardOpen(false);
                        setDiscardError("");
                    }
                }}
                title={t("whatsapp.discardTitle")}
                description={t("whatsapp.discardText")}
                confirmLabel={t("whatsapp.discardConfirm")}
                cancelLabel={t("whatsapp.cancel")}
                closeLabel={t("whatsapp.close")}
                tone="danger"
                loading={discarding}
                onConfirm={() => void confirmDiscard()}
            >
                {discardError !== "" && (
                    <SofaBanner tone="danger" title={t("whatsapp.discardError")}>
                        {discardError}
                    </SofaBanner>
                )}
            </SofaConfirmDialog>
        </div>
    );
}

function WizardHeader({
    step,
    fromTeam,
    onBack,
}: {
    step: 1 | 2 | 3;
    fromTeam: boolean;
    onBack: () => void;
}) {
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
                    {fromTeam ? t("whatsapp.backToTeam") : t("whatsapp.backToChannels")}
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

type LockedChoice = {
    agent: Agent | null;
    member: Person | null;
    noAssistant: boolean;
    department: string;
    departmentId: string;
};

function ChooseStep({
    agents,
    selectedId,
    people,
    selectedOwnerId,
    channels,
    departments,
    departmentId,
    locked,
    onSelect,
    onSelectOwner,
    onDepartment,
    onCreate,
}: {
    agents: Agent[];
    selectedId: string;
    people: Person[];
    selectedOwnerId: string;
    channels: ReturnType<typeof useChannelsData>["whatsappChannels"];
    departments: Department[];
    departmentId: string;
    locked: LockedChoice | null;
    onSelect: (id: string) => void;
    onSelectOwner: (actorId: string) => void;
    onDepartment: (id: string) => void;
    onCreate: () => void;
}) {
    const { translate: t } = useI18n();
    const [search, setSearch] = useState("");
    const noAssistant = selectedId === NO_ASSISTANT;
    const needsDepartment = departments.length > 0;
    const connectedNumbers = (agentId: string) =>
        channels.filter((item) => item.agent?.id === agentId && item.connected);
    const connectedSelectedAgent = connectedNumbers(selectedId);
    const searchTerm = normaliseSearch(search);
    const visiblePeople =
        searchTerm === ""
            ? people
            : people.filter((person) => {
                  const email = person.email?.trim() ?? "";
                  return (
                      normaliseSearch(person.name).includes(searchTerm) ||
                      (email !== "" && normaliseSearch(email).includes(searchTerm))
                  );
              });

    if (locked !== null) {
        const lockedDepartment = locked.department || t("element.none");
        return (
            <SofaCard padding="lg" className="poph-ch-wiz__card">
                <div className="poph-ch-wiz__card-top">
                    <div>
                        <h2 className="poph-ch-wiz__title">{t("whatsapp.chooseTitle")}</h2>
                        <p className="poph-ch-wiz__subtitle">
                            {t("whatsapp.chooseDescription")}
                        </p>
                    </div>
                </div>
                <div className="poph-ch-wiz__locked">
                    {locked.member !== null ? (
                        <div className="poph-ch-wiz__summary-agent">
                            <SofaAvatar
                                name={locked.member.name}
                                size={40}
                                identity="members"
                            />
                            <div>
                                <p className="poph-ch-wiz__summary-name">
                                    {locked.member.name}
                                </p>
                                <p className="poph-ch-wiz__summary-meta">
                                    {t("whatsapp.memberSummary", {
                                        name: locked.member.name,
                                    })}
                                </p>
                            </div>
                        </div>
                    ) : locked.noAssistant ? (
                        <div className="poph-ch-wiz__summary-agent">
                            <span className="poph-ch-wiz__agent-icon" aria-hidden="true">
                                <IconMessage size={20} />
                            </span>
                            <div>
                                <p className="poph-ch-wiz__summary-name">
                                    {t("whatsapp.noAssistantOption")}
                                </p>
                                <p className="poph-ch-wiz__summary-meta">
                                    {lockedDepartment}
                                </p>
                            </div>
                        </div>
                    ) : (
                        <div className="poph-ch-wiz__summary-agent">
                            {locked.agent !== null && (
                                <AgentAvatar
                                    name={locked.agent.name}
                                    size={40}
                                    orgId={locked.agent.org_id}
                                    agentId={locked.agent.id}
                                    avatarVersion={locked.agent.avatar_version}
                                    borderColor={locked.agent.avatar_border_color}
                                />
                            )}
                            <div>
                                <p className="poph-ch-wiz__summary-name">
                                    {locked.agent?.name ?? ""}
                                </p>
                                <p className="poph-ch-wiz__summary-meta">
                                    {locked.department || locked.agent?.slug || ""}
                                </p>
                            </div>
                        </div>
                    )}
                </div>
            </SofaCard>
        );
    }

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
                    const ownConnected = connectedNumbers(agent.id);
                    const firstConnected = ownConnected[0];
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
                            {firstConnected !== undefined ? (
                                <SofaTag tier="quiet">
                                    {ownConnected.length > 1
                                        ? t("whatsapp.alreadyUsesMore", {
                                              phone:
                                                  formatPhone(firstConnected.phone) ||
                                                  t("whatsapp.noPhone"),
                                              count: ownConnected.length - 1,
                                          })
                                        : t("whatsapp.alreadyUses", {
                                              phone:
                                                  formatPhone(firstConnected.phone) ||
                                                  t("whatsapp.noPhone"),
                                          })}
                                </SofaTag>
                            ) : (
                                <SofaTag tier="strong">{t("whatsapp.noWhatsapp")}</SofaTag>
                            )}
                        </button>
                    );
                })}
                {people.length > 0 && (
                    <div
                        className="poph-stack"
                        role="group"
                        aria-label={t("whatsapp.teamMembers")}
                    >
                        <p className="poph-ch-wiz__eyebrow">
                            {t("whatsapp.teamMembers")}
                        </p>
                        {people.length > MEMBERS_SEARCH_THRESHOLD && (
                            <SofaSearchField
                                label={t("whatsapp.membersSearch")}
                                placeholder={t("whatsapp.membersSearch")}
                                clearLabel={t("whatsapp.membersSearchClear")}
                                size="md"
                                value={search}
                                onValueChange={setSearch}
                            />
                        )}
                        {visiblePeople.map((person) => {
                            const active = person.actorId === selectedOwnerId;
                            const email = person.email?.trim() ?? "";
                            return (
                                <button
                                    key={person.actorId}
                                    type="button"
                                    className={`poph-ch-wiz__agent ${
                                        active ? "poph-ch-wiz__agent--selected" : ""
                                    }`}
                                    onClick={() => onSelectOwner(person.actorId)}
                                    aria-pressed={active}
                                >
                                    <span
                                        className={`poph-ch-wiz__radio ${
                                            active ? "poph-ch-wiz__radio--selected" : ""
                                        }`}
                                        aria-hidden="true"
                                    >
                                        {active && (
                                            <span className="poph-ch-wiz__radio-dot" />
                                        )}
                                    </span>
                                    <SofaAvatar
                                        name={person.name}
                                        size={40}
                                        identity="members"
                                    />
                                    <span className="poph-ch-wiz__agent-text">
                                        <span className="poph-ch-wiz__agent-name">
                                            {person.name}
                                        </span>
                                        {email !== "" && (
                                            <span className="poph-ch-wiz__agent-meta">
                                                {email}
                                            </span>
                                        )}
                                    </span>
                                </button>
                            );
                        })}
                        {visiblePeople.length === 0 && (
                            <p className="poph-ch-wiz__subtitle">
                                {t("whatsapp.membersNoResults")}
                            </p>
                        )}
                    </div>
                )}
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
            {connectedSelectedAgent.length > 0 && (
                <SofaBanner tone="info" title={t("whatsapp.sameAssistantNewNumber")} />
            )}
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
    conflict,
    conflictChannel,
    conflictBusy,
    conflictError,
    onDisconnectConflict,
    onGoToChannels,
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
    conflict: NumberConflict | null;
    conflictChannel: string;
    conflictBusy: boolean;
    conflictError: string;
    onDisconnectConflict: () => void;
    onGoToChannels: () => void;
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
    const conflictPhone =
        conflict === null ? "" : formatPhone(conflict.phone) || conflict.phone;

    return (
        <SofaCard padding="lg" className="poph-ch-wiz__card">
            {conflict !== null ? (
                <div
                    className="poph-ch-wiz__conflict"
                    role="alert"
                    aria-label={t("whatsapp.numberInUseTitle")}
                >
                    <SofaBanner tone="danger" title={t("whatsapp.numberInUseTitle")}>
                        <p className="poph-ch-wiz__conflict-text">
                            {t("whatsapp.numberInUseSameOrg", {
                                phone: conflictPhone,
                                channel: conflictChannel,
                            })}
                        </p>
                        {conflictError !== "" && (
                            <p className="poph-ch-wiz__error-hint">{conflictError}</p>
                        )}
                        <div className="poph-ch-wiz__conflict-actions">
                            <SofaButton
                                variant="danger"
                                size="sm"
                                loading={conflictBusy}
                                onClick={onDisconnectConflict}
                            >
                                {t("whatsapp.numberInUseDisconnect")}
                            </SofaButton>
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={onGoToChannels}
                            >
                                {t("whatsapp.numberInUseGoToChannels")}
                            </SofaButton>
                        </div>
                    </SofaBanner>
                </div>
            ) : (
                <>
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
                                        <div className="poph-ch-wiz__error-hint">
                                            {qrFailure.hint}
                                        </div>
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
                                                    {failed
                                                        ? t("whatsapp.qrExpired")
                                                        : t("whatsapp.qrExpired")}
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
                                                        {t("whatsapp.pairingCode", {
                                                            code: pairingCode,
                                                        })}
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
                            {source !== null && !expired && (
                                <span
                                    key={source}
                                    role="status"
                                    aria-live="polite"
                                    className="sofa-visually-hidden"
                                >
                                    {t("whatsapp.newQrAnnounced")}
                                </span>
                            )}
                        </>
                    )}

                    {!connected && <SofaBanner tone="info" title={t("whatsapp.qrInfo")} />}
                </>
            )}
        </SofaCard>
    );
}

function TestStep({
    agent,
    member,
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
    member: Person | null;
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
    const noAutomaticReply = member !== null || noAssistant;
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__card">
            <SofaBanner
                tone="success"
                title={t("whatsapp.connectedTitle", { phone: shownPhone })}
            >
                {member !== null
                    ? t("whatsapp.connectedTextMember", { name: member.name })
                    : noAssistant
                      ? t("whatsapp.connectedTextNoAssistant", {
                            department: shownDepartment,
                        })
                      : t("whatsapp.connectedText", { agent: agent?.name ?? "" })}
            </SofaBanner>

            {inbound === "not_configured" && (
                <SofaBanner tone="warn" title={t("whatsapp.inboundWarningTitle")}>
                    {member !== null
                        ? t("whatsapp.inboundWarningTextMember")
                        : t("whatsapp.inboundWarningText")}
                </SofaBanner>
            )}

            <div className="poph-ch-wiz__real-test">
                <h2 className="poph-ch-wiz__title">{t("whatsapp.testRealTitle")}</h2>
                <p className="poph-ch-wiz__subtitle">
                    {member !== null
                        ? t("whatsapp.testRealTextMember", {
                              phone: shownPhone,
                              name: member.name,
                          })
                        : noAssistant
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
                {noAutomaticReply ? (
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

            {!noAutomaticReply && (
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
    member,
    noAssistant,
    department,
}: {
    agent: Agent | null;
    member: Person | null;
    noAssistant: boolean;
    department: string;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">{t("whatsapp.summaryConnection")}</p>
            {member !== null && (
                <>
                    <div className="poph-ch-wiz__summary-agent">
                        <SofaAvatar name={member.name} size={40} identity="members" />
                        <div>
                            <p className="poph-ch-wiz__summary-name">{member.name}</p>
                            <p className="poph-ch-wiz__summary-meta">
                                {t("whatsapp.memberSummary", { name: member.name })}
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
    member,
    noAssistant,
    department,
    phone,
}: {
    agent: Agent | null;
    member: Person | null;
    noAssistant: boolean;
    department: string;
    phone: string;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">
                {member !== null ? t("whatsapp.chosenMember") : t("whatsapp.chosenAssistant")}
            </p>
            {member !== null && (
                <div className="poph-ch-wiz__summary-agent">
                    <SofaAvatar name={member.name} size={40} identity="members" />
                    <div>
                        <p className="poph-ch-wiz__summary-name">{member.name}</p>
                        <p className="poph-ch-wiz__summary-meta">
                            {t("whatsapp.memberSummary", { name: member.name })}
                        </p>
                    </div>
                </div>
            )}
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
    member,
    noAssistant,
    department,
    phone,
}: {
    agent: Agent | null;
    member: Person | null;
    noAssistant: boolean;
    department: string;
    phone: string;
}) {
    const { translate: t } = useI18n();
    const noAutomaticReply = member !== null || noAssistant;
    return (
        <SofaCard padding="lg" className="poph-ch-wiz__summary">
            <p className="poph-ch-wiz__eyebrow">{t("whatsapp.ready")}</p>
            <SummaryRow
                label={t("whatsapp.connectedNumber")}
                value={formatPhone(phone)}
            />
            {member !== null ? (
                <SummaryRow
                    label={t("whatsapp.summaryMember")}
                    value={member.name}
                />
            ) : (
                <SummaryRow
                    label={t("whatsapp.summaryAssistant")}
                    value={noAssistant ? t("whatsapp.summaryNone") : (agent?.name ?? "")}
                />
            )}
            <SummaryRow
                label={t("whatsapp.summarySituation")}
                value={
                    noAutomaticReply
                        ? t("whatsapp.summaryReceiving")
                        : t("whatsapp.summaryAnswering")
                }
            />
            {member === null && (
                <SummaryRow
                    label={
                        noAssistant
                            ? t("whatsapp.departmentLabel")
                            : t("whatsapp.summarySector")
                    }
                    value={department || t("element.none")}
                />
            )}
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
