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

const ORG = "org_speech";
const AGENT_ID = "agent_speech";
const MODE_KEY = "poph-console.mode";

const STRUCTURED: Structured = {
    identity: { name: "Bia", role: "Attendant", company: "Example", company_description: "" },
    principles: [{ rule: "never quote a price", fallback_action: "say_dont_know" }],
    scope: {
        does: "answers questions",
        does_not: "gives advice",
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
    tools: [],
    extra_instructions: "",
};

const INSTRUCTIONS: Instructions = {
    agent_id: AGENT_ID,
    org_id: ORG,
    structured: STRUCTURED,
    markdown: "# Bia\n\nHand-written instructions.",
    derived_from_json: true,
    version: 3,
    created_at: 1,
    updated_at: 1,
};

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

function workspace(): AgentWorkspaceValue {
    const noop = () => undefined;
    const done = async () => undefined;
    return {
        orgId: ORG,
        agentId: AGENT_ID,
        org: null,
        agent: AGENT,
        agents: [AGENT],
        instructions: INSTRUCTIONS,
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

function renderSpeech() {
    return render(
        <AffordanceProvider registry={new AffordanceRegistry()} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT_ID}/instructions`]}>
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
        </AffordanceProvider>,
    );
}

describe("AgentSpeech save bar and rules", () => {
    beforeEach(() => window.localStorage.clear());
    afterEach(() => cleanup());

    it("uses the quiet save bar while clean and restores the sticky bar when dirty", async () => {
        const view = renderSpeech();
        const saveBar = view.container.querySelector(".poph-sp__save");
        const saveButton = screen.getByRole("button", { name: "Save changes" });
        const discardButton = screen.getByRole("button", { name: "Discard" });

        expect(saveBar).not.toBeNull();
        expect(saveBar).toHaveClass("poph-ag-save--quiet");
        expect(saveBar?.querySelector(".poph-ag-save__actions")).not.toBeNull();
        expect(screen.getByText("Version 3 · Saved just now")).toBeInTheDocument();
        expect(saveButton).toBeDisabled();
        expect(discardButton).toBeDisabled();

        await userEvent.type(screen.getByDisplayValue("Bia"), "!");

        expect(saveBar).not.toHaveClass("poph-ag-save--quiet");
        expect(screen.getByText("Unsaved changes")).toBeInTheDocument();
        expect(saveButton).toBeEnabled();
        expect(discardButton).toBeEnabled();

        await userEvent.click(discardButton);

        expect(saveBar).toHaveClass("poph-ag-save--quiet");
        expect(saveButton).toBeDisabled();
    });

    it("shows the rule column headers and keeps the field labels accessible", () => {
        const view = renderSpeech();
        const head = view.container.querySelector(".poph-sp__rules-head");
        const indexCells = view.container.querySelectorAll(".poph-sp__rule-index");

        expect(head).not.toBeNull();
        expect(head).toHaveAttribute("aria-hidden", "true");
        expect(head).toHaveTextContent("Rule");
        expect(head).toHaveTextContent("When it cannot comply");
        expect(indexCells).toHaveLength(1);
        expect(indexCells[0]).toHaveTextContent("01");
        expect(screen.getByLabelText("Rule 1")).toHaveValue("never quote a price");
        expect(screen.getByLabelText("When it cannot comply")).toHaveValue("say_dont_know");
        expect(screen.getByRole("button", { name: "Remove rule 1" })).toBeInTheDocument();
    });

    it("adds and removes rules while keeping the row indexes in order", async () => {
        const view = renderSpeech();

        await userEvent.click(screen.getByRole("button", { name: "+ Add rule" }));

        expect(screen.getByLabelText("Rule 2")).toBeInTheDocument();
        expect(view.container.querySelectorAll(".poph-sp__rule-index")).toHaveLength(2);
        expect(view.container.querySelectorAll(".poph-sp__rule-index")[1]).toHaveTextContent("02");

        await userEvent.click(screen.getByRole("button", { name: "Remove rule 2" }));

        expect(screen.queryByLabelText("Rule 2")).toBeNull();
        expect(screen.getByLabelText("Rule 1")).toBeInTheDocument();
    });

    it("keeps the free-text editor and preview in the shared grid", async () => {
        window.localStorage.setItem(MODE_KEY, "advanced");
        const view = renderSpeech();

        await userEvent.click(screen.getByRole("button", { name: "Free text" }));

        expect(view.container.querySelector(".poph-sp__grid--free")).not.toBeNull();
        expect(
            screen.getByRole("heading", { level: 2, name: "Full instructions (Markdown)" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Show full text" })).toBeInTheDocument();
    });
});
