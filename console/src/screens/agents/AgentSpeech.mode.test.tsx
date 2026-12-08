import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import type { Instructions, Structured } from "../../api/instructions";
import { AffordanceProvider, AffordanceRegistry, PauseController } from "../../assistant";
import { AgentWorkspaceProvider, type AgentWorkspaceValue } from "../../components/agents/agentData";
import { GuardChangesProvider } from "../../components/GuardChanges";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { AgentSpeech } from "./AgentSpeech";

const ORG = "org_mode";
const AGENT_ID = "agent_mode";
const MODE_KEY = "poph-console.mode";

const STRUCTURED: Structured = {
    identity: { name: "Bia", role: "Attendant", company: "Example", company_description: "" },
    principles: [{ rule: "never quote a price", fallback_action: "say_dont_know" }],
    scope: { does: "answers questions", does_not: "gives advice", handoff: { department_id: "", reasons: [] } },
    flow_steps: [],
    tone: {
        language: "pt-BR",
        style: "professional",
        emoji_policy: "moderate",
        format: "simple_lists",
        extra_restrictions: "",
    },
    tools: [],
    extra_instructions: "",
};

function instructions(freeText: boolean): Instructions {
    return {
        agent_id: AGENT_ID,
        org_id: ORG,
        structured: STRUCTURED,
        markdown: "# Bia\n\nHand-written instructions.",
        derived_from_json: !freeText,
        version: 3,
        created_at: 1,
        updated_at: 1,
    };
}

const AGENT: Agent = {
    id: AGENT_ID,
    org_id: ORG,
    name: "Bia",
    slug: "bia",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
};

function workspace(freeText: boolean): AgentWorkspaceValue {
    const noop = () => undefined;
    const done = async () => undefined;
    return {
        orgId: ORG,
        agentId: AGENT_ID,
        org: null,
        agent: AGENT,
        agents: [AGENT],
        instructions: instructions(freeText),
        integrations: [],
        groups: [],
        files: [],
        tests: [],
        departments: [],
        loading: false,
        error: null,
        reload: noop,
        replaceAgent: noop,
        replaceInstructions: noop,
        replaceIntegrations: noop,
        replaceGroups: noop,
        replaceFiles: noop,
        replaceTests: noop,
        refreshFiles: done,
        refreshGroups: done,
        refreshTests: done,
    };
}

function renderSpeech(freeText: boolean) {
    return render(
        <AffordanceProvider registry={new AffordanceRegistry()} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT_ID}/instructions`]}>
                <GuardChangesProvider>
                    <ConsoleModeProvider>
                        <Routes>
                            <Route
                                path="/orgs/:orgId/agents/:agentId/instructions"
                                element={
                                    <AgentWorkspaceProvider value={workspace(freeText)}>
                                        <AgentSpeech />
                                    </AgentWorkspaceProvider>
                                }
                            />
                        </Routes>
                    </ConsoleModeProvider>
                </GuardChangesProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

describe("instructions editing mode", () => {
    beforeEach(() => window.localStorage.clear());
    afterEach(() => cleanup());

    it("shows only the guided editor outside Advanced mode, with no mode switch", () => {
        const view = renderSpeech(false);

        expect(screen.queryByText("Free text")).toBeNull();
        expect(screen.queryByText("Guided")).toBeNull();
        expect(view.container.querySelector(".poph-sp__mode")).toBeNull();
        expect(screen.getByDisplayValue("Bia")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Open in Advanced mode" })).toBeNull();
    });

    it("keeps the Guided and Free text switch in Advanced mode", () => {
        window.localStorage.setItem(MODE_KEY, "advanced");
        renderSpeech(false);

        expect(screen.getByText("Guided")).toBeInTheDocument();
        expect(screen.getByText("Free text")).toBeInTheDocument();
    });

    it("opens a hand-written assistant on the guided editor and warns that saving replaces the text", async () => {
        const view = renderSpeech(true);

        expect(screen.queryByText("Free text")).toBeNull();
        expect(screen.getByDisplayValue("Bia")).toBeInTheDocument();
        expect(screen.getByText("This assistant uses a hand-written text.")).toBeInTheDocument();

        await userEvent.click(screen.getByRole("button", { name: "Open in Advanced mode" }));

        expect(window.localStorage.getItem(MODE_KEY)).toBe("advanced");
        expect(screen.getByText("Free text")).toBeInTheDocument();
        expect(view.container.querySelector(".poph-sp__grid--free")).not.toBeNull();
    });
});
