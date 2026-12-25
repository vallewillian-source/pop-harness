import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { FakeServer } from "../../testing/server";
import { AgentWorkspaceProvider, type AgentWorkspaceValue } from "../../components/agents/agentData";
import { GuardChangesProvider } from "../../components/GuardChanges";
import type { Agent } from "../../api/agents";
import { AgentAdvancedTab } from "./AgentAdvancedTab";

const ORG = "org_1";
const AGENT_ID = "ag_1";

function agent(overrides: Partial<Agent> = {}): Agent {
    return {
        id: AGENT_ID,
        org_id: ORG,
        name: "Sofia",
        slug: "sofia",
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        provider: "",
        model: "",
        version: 3,
        created_at: 1,
        updated_at: 1,
        ...overrides,
    };
}

function workspace(value: Partial<AgentWorkspaceValue>): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT_ID,
        org: null,
        agent: agent(),
        agents: [],
        instructions: null,
        integrations: [],
        groups: [],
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
        ...value,
    };
}

function build(value: Partial<AgentWorkspaceValue>) {
    return render(
        <MemoryRouter>
            <GuardChangesProvider>
                <AgentWorkspaceProvider value={workspace(value)}>
                    <AgentAdvancedTab />
                </AgentWorkspaceProvider>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

describe("AgentAdvancedTab instance default", () => {
    it("shows the instance default model when provider and model are empty", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: {
                    llm: { configured: true, default_model: "gemini-instance-default" },
                    search: { ready: true },
                    handoff: { native_tool: true },
                    contacts: { available: true },
                },
            })
            .install();

        build({ agent: agent({ provider: "", model: "" }) });

        expect(
            await screen.findByRole("option", {
                name: "Instance default (gemini-instance-default)",
            }),
        ).toBeInTheDocument();
        expect(screen.getByText("Instance default provider")).toBeInTheDocument();
    });

    it("keeps the explicit model when the assistant has one", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: {
                    llm: { configured: true, default_model: "gemini-instance-default" },
                    search: { ready: true },
                    handoff: { native_tool: true },
                    contacts: { available: true },
                },
            })
            .install();

        build({
            agent: agent({ provider: "antigravity2api", model: "gemini-own" }),
            agents: [agent({ provider: "antigravity2api", model: "gemini-own" })],
        });

        expect(
            await screen.findByRole("option", { name: /gemini-own/ }),
        ).toBeInTheDocument();
    });
});
