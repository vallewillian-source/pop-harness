import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import { SessionProvider } from "../../session/Session";
import { ConsoleModeProvider } from "../shell/mode";
import { setLocale } from "../../i18n";
import { AgentHeader } from "./AgentHeader";
import { AgentWorkspaceProvider, type AgentWorkspaceValue } from "./agentData";

const ORG = "org_1";
const SESSION_KEY = "poph-console.sessao";

function agent(id: string, name: string, status = "active"): Agent {
    return {
        id,
        org_id: ORG,
        name,
        slug: id,
        description: "Answers questions and books appointments.",
        status,
        provider: "antigravity",
        model: "model-1",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

const whatsapp: Integration = {
    id: "int_1",
    agent_id: "ag_1",
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
};

function workspace(current: Agent, agents: Agent[], integrations: Integration[]): AgentWorkspaceValue {
    const noop = () => undefined;
    const done = () => Promise.resolve();
    return {
        orgId: ORG,
        agentId: current.id,
        org: { id: ORG, name: "Example Org" } as AgentWorkspaceValue["org"],
        agent: current,
        agents,
        instructions: null,
        integrations,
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

function renderHeader(value: AgentWorkspaceValue) {
    const path = `/orgs/${ORG}/agents/${value.agentId}/instructions`;
    return render(
        <SessionProvider>
            <ConsoleModeProvider>
                <MemoryRouter initialEntries={[path]}>
                    <Routes>
                        <Route
                            path="/orgs/:orgId/agents/:agentId/*"
                            element={
                                <AgentWorkspaceProvider value={value}>
                                    <AgentHeader />
                                </AgentWorkspaceProvider>
                            }
                        />
                    </Routes>
                </MemoryRouter>
            </ConsoleModeProvider>
        </SessionProvider>,
    );
}

describe("assistant header", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        window.sessionStorage.setItem(
            SESSION_KEY,
            JSON.stringify({
                token: "pophg_test",
                scope: "global",
                orgs: [{ id: ORG, name: "Example Org" }],
                kind: "token",
                role: null,
                level: "admin",
                user: null,
            }),
        );
    });

    afterEach(() => setLocale("en-US"));

    it("is one title line: name, then status and channel, with no eyebrow or description", () => {
        const bia = agent("ag_1", "Bia");
        const view = renderHeader(workspace(bia, [bia], [whatsapp]));

        const headings = screen.getAllByRole("heading", { level: 1 });
        expect(headings).toHaveLength(1);
        expect(headings[0]).toHaveTextContent(/^Bia$/);

        const header = view.container.querySelector("header.poph-page-header.poph-ag") as HTMLElement;
        expect(header).not.toBeNull();
        expect(header.querySelector(".poph-ag__state")).toHaveTextContent("Active·WhatsApp");
        expect(header).not.toHaveTextContent(/Example Org/i);
        expect(header).not.toHaveTextContent(/Answers questions/);
        expect(header).not.toHaveTextContent(/Replies in/);
        expect(header.querySelector("p")).toBeNull();
        expect(screen.getByRole("tablist")).toBeInTheDocument();
    });

    it("shows the assistant switcher only when there is another assistant to switch to", async () => {
        const bia = agent("ag_1", "Bia");
        const leo = agent("ag_2", "Leo", "inactive");

        const single = renderHeader(workspace(bia, [bia], []));
        expect(screen.queryByRole("button", { name: "Switch assistant" })).toBeNull();
        single.unmount();

        renderHeader(workspace(bia, [bia, leo], []));
        await userEvent.click(screen.getByRole("button", { name: "Switch assistant" }));
        expect(await screen.findByRole("menuitem", { name: "Leo" })).toBeInTheDocument();
    });

    it("opens the avatar editor from the avatar trigger for a writer", async () => {
        const bia = agent("ag_1", "Bia");
        const view = renderHeader(workspace(bia, [bia], []));

        const trigger = screen.getByRole("button", { name: "Edit avatar for Bia" });
        expect(trigger).toHaveClass("poph-ag__avatar-trigger");
        expect(trigger.querySelector(".poph-ag__avatar-scrim")).not.toBeNull();
        expect(trigger.querySelector(".poph-ag__avatar-badge")).not.toBeNull();
        expect(trigger.querySelector(".sofa-avatar")).not.toBeNull();

        await userEvent.click(trigger);
        expect(await screen.findByRole("dialog")).toBeInTheDocument();
        expect(screen.getByText("Edit assistant avatar")).toBeInTheDocument();
        view.unmount();
    });

    it("shows no edit trigger to a read-only user", () => {
        window.sessionStorage.setItem(
            SESSION_KEY,
            JSON.stringify({
                token: "poph_readonly",
                scope: "org",
                orgs: [{ id: ORG, name: "Example Org" }],
                kind: "human",
                role: "viewer",
                level: "read",
                user: null,
            }),
        );
        const bia = agent("ag_1", "Bia");
        const view = renderHeader(workspace(bia, [bia], []));

        expect(screen.queryByRole("button", { name: "Edit avatar for Bia" })).toBeNull();
        expect(view.container.querySelector(".poph-ag__avatar-trigger")).toBeNull();
        expect(view.container.querySelector(".poph-ag__avatar.sofa-avatar")).not.toBeNull();
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("names a paused assistant's state without a channel when it has none", () => {
        const leo = agent("ag_2", "Leo", "inactive");
        const view = renderHeader(workspace(leo, [leo], []));

        const state = view.container.querySelector(".poph-ag__state") as HTMLElement;
        expect(state).toHaveTextContent(/^Paused$/);
    });
});
