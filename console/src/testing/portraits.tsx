import { cleanup, render, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { vi } from "vitest";
import type { Agent } from "../api/agents";
import type { Org } from "../api/client";
import type { Instructions, Structured } from "../api/instructions";
import { AgentKnowledgeTab } from "../screens/agents/AgentKnowledgeTab";
import { AgentSpeech } from "../screens/agents/AgentSpeech";
import { ConversationComposer } from "../components/inbox/ConversationComposer";
import {
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
    serializeFor,
    type SnapshotScreen,
} from "../assistant";
import { AgentWorkspaceProvider, type AgentWorkspaceValue } from "../components/agents/agentData";
import { GuardChangesProvider } from "../components/GuardChanges";
import { ConsoleModeProvider } from "../components/shell/mode";
import { FakeServer } from "./server";

export const PORTRAIT_ORG = "org_portrait";
export const PORTRAIT_AGENT = "agent_portrait";

export type PortraitSample = {
    screen: SnapshotScreen;
    portrait: string;
    tokens: number;
};

const STRUCTURED: Structured = {
    identity: {
        name: "Beatriz",
        role: "Attendant",
        company: "Example Dentistry",
        company_description: "Dental clinic in Sao Paulo.",
    },
    principles: [
        { rule: "never quote a price outside the catalog", fallback_action: "say_dont_know" },
        { rule: "confirm the appointment before closing the conversation", fallback_action: "transfer" },
    ],
    scope: {
        does: "books appointments and answers questions about opening hours and insurance",
        does_not: "talks about prices outside the catalog or gives medical advice",
        handoff: { department_id: "", reasons: [] },
    },
    flow_steps: [],
    tone: {
        language: "pt-BR",
        style: "professional",
        emoji_policy: "moderate",
        format: "simple_lists",
        extra_restrictions: "",
    },
    tools: [
        { name: "consultar_base", enabled: true, when_to_use: "question about opening hours" },
        { name: "buscar_produto", enabled: true, when_to_use: "question about a product" },
        { name: "enviar_arquivo", enabled: false, when_to_use: "" },
        { name: "transferir", enabled: true, when_to_use: "the person asks for a human" },
    ],
    extra_instructions: "",
};

const INSTRUCTIONS: Instructions = {
    agent_id: PORTRAIT_AGENT,
    org_id: PORTRAIT_ORG,
    structured: STRUCTURED,
    markdown:
        "# Beatriz, Attendant at Example Dentistry\n\n## Non-negotiable principles\n\n1. **never quote a price outside the catalog**\n2. **confirm the appointment before closing the conversation**",
    derived_from_json: true,
    version: 2,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

const AGENT: Agent = {
    id: PORTRAIT_AGENT,
    org_id: PORTRAIT_ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "Clinic attendant",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

const ORG = {
    id: PORTRAIT_ORG,
    name: "Example Dentistry",
    slug: "example-dentistry",
    status: "active",
    version: 1,
    config: {},
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
} as Org;

function workspace(groups: AgentWorkspaceValue["groups"] = []): AgentWorkspaceValue {
    return {
        orgId: PORTRAIT_ORG,
        agentId: PORTRAIT_AGENT,
        org: ORG,
        agent: AGENT,
        agents: [AGENT],
        instructions: INSTRUCTIONS,
        integrations: [],
        groups,
        files: [],
        tests: [],
        departments: [],
        loading: false,
        error: null,
        reload: () => undefined,
        replaceAgent: () => undefined,
        replaceInstructions: () => undefined,
        replaceIntegrations: () => undefined,
        replaceGroups: () => undefined,
        replaceFiles: () => undefined,
        replaceTests: () => undefined,
        refreshFiles: async () => undefined,
        refreshGroups: async () => undefined,
        refreshTests: async () => undefined,
    };
}

function serialize(registry: AffordanceRegistry, screen: SnapshotScreen): PortraitSample {
    const { snapshot, tokens } = serializeFor(screen, registry);
    return { screen, portrait: snapshot, tokens };
}

function withProvider(registry: AffordanceRegistry) {
    return (
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${PORTRAIT_ORG}/agents/${PORTRAIT_AGENT}/instructions`]}>
                <GuardChangesProvider>
                    <ConsoleModeProvider>
                        <Routes>
                            <Route
                                path="/orgs/:orgId/agents/:agentId/instructions"
                                element={
                                    <AgentWorkspaceProvider value={workspace()}>
                                        <AgentSpeech />
                                    </AgentWorkspaceProvider>
                                }
                            />
                        </Routes>
                    </ConsoleModeProvider>
                </GuardChangesProvider>
            </MemoryRouter>
        </AffordanceProvider>
    );
}

export function mountInstructions(registry: AffordanceRegistry): void {
    render(withProvider(registry));
}

export async function instructionsPortrait(): Promise<PortraitSample> {
    const registry = new AffordanceRegistry();
    mountInstructions(registry);
    await waitFor(() => {
        if (!registry.has("agents.save")) throw new Error("instructions affordances are not registered yet");
    });
    const sample = serialize(registry, {
        route: "agents.instructions",
        level: "write",
        scope: `agent:${PORTRAIT_AGENT}`,
    });
    cleanup();
    return sample;
}

function knowledgeServer() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${PORTRAIT_ORG}/knowledge?limit=`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "group-1",
                        org_id: PORTRAIT_ORG,
                        name: "Store policies",
                        description: "Delivery and shipping",
                        status: "active",
                        version: 1,
                        created_at: 1_700_000_000_000,
                        updated_at: 1_700_000_000_000,
                        agents: [PORTRAIT_AGENT],
                    },
                    {
                        id: "group-2",
                        org_id: PORTRAIT_ORG,
                        name: "Frequently asked questions",
                        description: "General questions",
                        status: "active",
                        version: 1,
                        created_at: 1_700_000_000_000,
                        updated_at: 1_700_000_000_000,
                        agents: [PORTRAIT_AGENT],
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", "/items", (call) => {
            const id = call.url.split("/knowledge/")[1]?.split("/")[0] ?? "";
            return {
                status: 200,
                body: {
                    items:
                        id === "group-1"
                            ? [
                                  {
                                      id: "item-1",
                                      org_id: PORTRAIT_ORG,
                                      group_id: id,
                                      title: "Delivery deadline",
                                      content: "The delivery deadline for the countryside is up to 8 business days.",
                                      tags: ["delivery"],
                                      position: 0,
                                      status: "active",
                                      version: 1,
                                      created_at: 1_700_000_000_000,
                                      updated_at: 1_700_000_000_000,
                                  },
                              ]
                            : [],
                    next_cursor: null,
                },
            };
        })
        .install();
}

export async function knowledgePortrait(): Promise<PortraitSample> {
    knowledgeServer();
    const registry = new AffordanceRegistry();
    const groups = [
        {
            id: "group-1",
            org_id: PORTRAIT_ORG,
            name: "Store policies",
            description: "Delivery and shipping",
            status: "active",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            agents: [PORTRAIT_AGENT],
        },
        {
            id: "group-2",
            org_id: PORTRAIT_ORG,
            name: "Frequently asked questions",
            description: "General questions",
            status: "active",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            agents: [PORTRAIT_AGENT],
        },
    ];
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${PORTRAIT_ORG}/agents/${PORTRAIT_AGENT}/knowledge-base`]}>
                <GuardChangesProvider>
                    <ConsoleModeProvider>
                        <Routes>
                            <Route
                                path="/orgs/:orgId/agents/:agentId/knowledge-base"
                                element={
                                    <AgentWorkspaceProvider value={workspace(groups)}>
                                        <AgentKnowledgeTab />
                                    </AgentWorkspaceProvider>
                                }
                            />
                        </Routes>
                    </ConsoleModeProvider>
                </GuardChangesProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
    await waitFor(() => {
        if (!registry.has("knowledge.item")) {
            throw new Error("knowledge affordances are not registered yet");
        }
        const item = registry.get("knowledge.item");
        if ((item?.total ?? 0) === 0) throw new Error("knowledge items are still loading");
    });
    const sample = serialize(registry, {
        route: "agents.knowledge",
        level: "write",
        scope: `agent:${PORTRAIT_AGENT}`,
    });
    cleanup();
    vi.unstubAllGlobals();
    return sample;
}

export async function composerPortrait(): Promise<PortraitSample> {
    const registry = new AffordanceRegistry();
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <ConversationComposer
                canReply={true}
                closed={false}
                aiActive={false}
                actorName="Marina Souza"
                sending={false}
                error={null}
                conflict={false}
                onReload={() => undefined}
                onSend={async () => true}
            />
        </AffordanceProvider>,
    );
    await waitFor(() => {
        if (!registry.has("inbox.send")) throw new Error("composer affordances are not registered yet");
    });
    const sample = serialize(registry, {
        route: "inbox.conversation",
        level: "write",
        scope: "conversation:conv_portrait",
    });
    cleanup();
    return sample;
}

export async function allPortraits(): Promise<PortraitSample[]> {
    return [await instructionsPortrait(), await knowledgePortrait(), await composerPortrait()];
}
