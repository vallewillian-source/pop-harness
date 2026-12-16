import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from "react";
import { getOrg } from "../../api/orgs";
import { getAgent, listAgents, type Agent } from "../../api/agents";
import { readInstructions, type Instructions } from "../../api/instructions";
import { listIntegrations, type Integration } from "../../api/integrations";
import { getGroup, listGroups, type KnowledgeGroup } from "../../api/knowledge";
import { listFiles, type LibraryFile } from "../../api/files";
import { listTestConversations, type TestConversation } from "../../api/testChat";
import { listStructure, type Department } from "../../api/structure";
import type { Org } from "../../api/client";


async function withLinkedAgents(orgId: string, groups: KnowledgeGroup[]): Promise<KnowledgeGroup[]> {
    return Promise.all(
        groups.map(async (group) => {
            if (group.agents !== undefined) return group;
            try {
                const full = await getGroup(orgId, group.id);
                return { ...group, agents: full.agents };
            } catch {
                return group;
            }
        }),
    );
}


export type AgentWorkspaceValue = {
    orgId: string;
    agentId: string;
    org: Org | null;
    agent: Agent | null;
    agents: Agent[];
    instructions: Instructions | null;
    integrations: Integration[];
    groups: KnowledgeGroup[];
    files: LibraryFile[];
    tests: TestConversation[];
    departments: Department[];
    loading: boolean;
    error: unknown;
    reload: () => void;
    replaceAgent: (agent: Agent) => void;
    replaceInstructions: (instructions: Instructions) => void;
    replaceIntegrations: (integrations: Integration[]) => void;
    replaceGroups: (groups: KnowledgeGroup[]) => void;
    replaceFiles: (files: LibraryFile[]) => void;
    replaceTests: (tests: TestConversation[]) => void;
    refreshFiles: () => Promise<void>;
    refreshGroups: () => Promise<void>;
    refreshTests: () => Promise<void>;
};

const AgentWorkspaceContext = createContext<AgentWorkspaceValue | null>(null);

export function AgentWorkspaceProvider({
    value,
    children,
}: {
    value: AgentWorkspaceValue;
    children: ReactNode;
}) {
    return (
        <AgentWorkspaceContext.Provider value={value}>
            {children}
        </AgentWorkspaceContext.Provider>
    );
}

export function useAgentWorkspace(): AgentWorkspaceValue {
    const context = useContext(AgentWorkspaceContext);
    if (!context) throw new Error("useAgentWorkspace needs AgentWorkspaceProvider");
    return context;
}

export function useAgentWorkspaceData(orgId: string, agentId: string): AgentWorkspaceValue {
    const [org, setOrg] = useState<Org | null>(null);
    const [agent, setAgent] = useState<Agent | null>(null);
    const [agents, setAgents] = useState<Agent[]>([]);
    const [instructions, setInstructions] = useState<Instructions | null>(null);
    const [integrations, setIntegrations] = useState<Integration[]>([]);
    const [groups, setGroups] = useState<KnowledgeGroup[]>([]);
    const [files, setFiles] = useState<LibraryFile[]>([]);
    const [tests, setTests] = useState<TestConversation[]>([]);
    const [departments, setDepartments] = useState<Department[]>([]);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        let alive = true;
        setLoading(true);
        setError(null);
        Promise.all([
            getOrg(orgId),
            getAgent(orgId, agentId),
            listAgents(orgId),
            readInstructions(orgId, agentId).catch(() => null),
            listIntegrations(orgId, agentId).catch(() => [] as Integration[]),
            listGroups(orgId)
                .then((items) => withLinkedAgents(orgId, items))
                .catch(() => [] as KnowledgeGroup[]),
            listFiles(orgId, agentId).catch(() => [] as LibraryFile[]),
            listTestConversations(orgId, agentId).then(
                (result) => result.items,
                () => [] as TestConversation[],
            ),
            listStructure("department", orgId).catch(() => [] as Department[]),
        ])
            .then(
                ([
                    nextOrg,
                    nextAgent,
                    nextAgents,
                    nextInstructions,
                    nextIntegrations,
                    nextGroups,
                    nextFiles,
                    nextTests,
                    nextDepartments,
                ]) => {
                    if (!alive) return;
                    setOrg(nextOrg);
                    setAgent(nextAgent);
                    setAgents(nextAgents);
                    setInstructions(nextInstructions);
                    setIntegrations(nextIntegrations);
                    setGroups(nextGroups);
                    setFiles(nextFiles);
                    setTests(nextTests);
                    setDepartments(nextDepartments);
                    setLoading(false);
                },
                (failure: unknown) => {
                    if (!alive) return;
                    setError(failure);
                    setLoading(false);
                },
            );
        return () => {
            alive = false;
        };
    }, [orgId, agentId, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);

    const replaceAgent = useCallback((next: Agent) => {
        setAgent(next);
        setAgents((current) => current.map((item) => (item.id === next.id ? next : item)));
    }, []);

    const refreshFiles = useCallback(async () => {
        const items = await listFiles(orgId, agentId).catch(() => [] as LibraryFile[]);
        setFiles(items);
    }, [orgId, agentId]);

    const refreshGroups = useCallback(async () => {
        const items = await listGroups(orgId).catch(() => [] as KnowledgeGroup[]);
        setGroups(await withLinkedAgents(orgId, items));
    }, [orgId]);

    const refreshTests = useCallback(async () => {
        const items = await listTestConversations(orgId, agentId).then(
            (result) => result.items,
            () => [] as TestConversation[],
        );
        setTests(items);
    }, [orgId, agentId]);

    return useMemo(
        () => ({
            orgId,
            agentId,
            org,
            agent,
            agents,
            instructions,
            integrations,
            groups,
            files,
            tests,
            departments,
            loading,
            error,
            reload,
            replaceAgent,
            replaceInstructions: setInstructions,
            replaceIntegrations: setIntegrations,
            replaceGroups: setGroups,
            replaceFiles: setFiles,
            replaceTests: setTests,
            refreshFiles,
            refreshGroups,
            refreshTests,
        }),
        [
            orgId,
            agentId,
            org,
            agent,
            agents,
            instructions,
            integrations,
            groups,
            files,
            tests,
            departments,
            loading,
            error,
            reload,
            replaceAgent,
            refreshFiles,
            refreshGroups,
            refreshTests,
        ],
    );
}

export type AgentsOverview = {
    agents: Agent[];
    groups: KnowledgeGroup[];
    departments: Department[];
    integrations: Record<string, Integration[]>;
    loading: boolean;
    error: unknown;
    reload: () => void;
};

export function useAgentsOverview(orgId: string): AgentsOverview {
    const [agents, setAgents] = useState<Agent[]>([]);
    const [groups, setGroups] = useState<KnowledgeGroup[]>([]);
    const [departments, setDepartments] = useState<Department[]>([]);
    const [integrations, setIntegrations] = useState<Record<string, Integration[]>>({});
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<unknown>(null);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        let alive = true;
        setLoading(true);
        setError(null);
        Promise.all([
            listAgents(orgId),
            listGroups(orgId)
                .then((items) => withLinkedAgents(orgId, items))
                .catch(() => [] as KnowledgeGroup[]),
            listStructure("department", orgId).catch(() => [] as Department[]),
        ])
            .then(async ([nextAgents, nextGroups, nextDepartments]) => {
                const pairs = await Promise.all(
                    nextAgents.map(async (agent) => {
                        const list = await listIntegrations(orgId, agent.id).catch(
                            () => [] as Integration[],
                        );
                        return [agent.id, list] as const;
                    }),
                );
                if (!alive) return;
                setAgents(nextAgents);
                setGroups(nextGroups);
                setDepartments(nextDepartments);
                setIntegrations(Object.fromEntries(pairs));
                setLoading(false);
            })
            .catch((failure: unknown) => {
                if (!alive) return;
                setError(failure);
                setLoading(false);
            });
        return () => {
            alive = false;
        };
    }, [orgId, tick]);

    const reload = useCallback(() => setTick((value) => value + 1), []);
    return { agents, groups, departments, integrations, loading, error, reload };
}

export function agentChannel(integrations: Integration[]): Integration | null {
    return integrations.find((item) => item.kind === "whatsapp") ?? integrations[0] ?? null;
}

export function channelLabel(integration: Integration | null): string | null {
    if (!integration) return null;
    if (integration.kind === "whatsapp") return "WhatsApp";
    if (["site", "website", "web", "chat"].includes(integration.kind)) return "Site";
    if (integration.kind === "element" || integration.kind === "matrix") return "Matrix";
    return integration.kind;
}

export function agentGroups(groups: KnowledgeGroup[], agentId: string): KnowledgeGroup[] {
    return groups.filter((group) => (group.agents ?? []).includes(agentId));
}
