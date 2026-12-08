import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../../api/agents";
import type { AgentsOverview } from "../../components/agents/agentData";

const store = vi.hoisted(() => ({ overview: null as AgentsOverview | null }));

vi.mock("../../components/agents/agentData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../components/agents/agentData")>();
    return { ...actual, useAgentsOverview: () => store.overview as AgentsOverview };
});

vi.mock("../../components/agents/list/useKnowledgeCounts", () => ({
    useKnowledgeCounts: () => ({}),
}));

import { SessionProvider } from "../../session/Session";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { setLocale } from "../../i18n";
import { AgentsList } from "./AgentsList";

const ORG = "org_1";
const SESSION_KEY = "poph-console.sessao";

function prepareSession(level: "admin" | "write" | "read"): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "pophg_test",
            scope: "global",
            orgs: [{ id: ORG, name: "Example" }],
            kind: "token",
            role: null,
            level,
            user: null,
        }),
    );
}

function agent(id: string, name: string, status = "active"): Agent {
    return {
        id,
        org_id: ORG,
        name,
        slug: id,
        description: "",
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

function overview(agents: Agent[], overrides: Partial<AgentsOverview> = {}): AgentsOverview {
    return {
        agents,
        groups: [],
        departments: [],
        integrations: {},
        loading: false,
        error: null,
        reload: () => undefined,
        ...overrides,
    };
}

function renderList() {
    return render(
        <SessionProvider>
            <ConsoleModeProvider>
                <MemoryRouter initialEntries={[`/orgs/${ORG}/agents`]}>
                    <Routes>
                        <Route path="/orgs/:orgId/agents" element={<AgentsList />} />
                        <Route path="/orgs/:orgId/agents/new" element={<p>wizard</p>} />
                    </Routes>
                </MemoryRouter>
            </ConsoleModeProvider>
        </SessionProvider>,
    );
}

describe("assistants list header", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareSession("admin");
        store.overview = overview([agent("ag_1", "Bia"), agent("ag_2", "Leo", "inactive")]);
    });

    afterEach(() => setLocale("en-US"));

    it("has a single h1 named Assistants and nothing but title, count and action", () => {
        const view = renderList();

        const headings = screen.getAllByRole("heading", { level: 1 });
        expect(headings).toHaveLength(1);
        expect(headings[0]).toHaveTextContent(/^Assistants$/);

        const header = view.container.querySelector("header.poph-al-head") as HTMLElement;
        expect(header.querySelector("p")).toBeNull();
        expect(header.querySelectorAll("button")).toHaveLength(1);
        expect(view.container.querySelector(".poph-al-head__eyebrow")).toBeNull();
        expect(view.container.querySelector(".poph-al-head__description")).toBeNull();
        expect(view.container.querySelector(".poph-al-toolbar__count")).toBeNull();
    });

    it("shows the total as quiet metadata with an accessible name", () => {
        renderList();

        expect(screen.getByText("2 assistants")).toBeInTheDocument();
        expect(screen.getByText("2", { selector: "[aria-hidden='true']" })).toBeInTheDocument();
    });

    it("uses the singular for one assistant", () => {
        store.overview = overview([agent("ag_1", "Bia")]);
        renderList();

        expect(screen.getByText("1 assistant")).toBeInTheDocument();
    });

    it("keeps the primary action as a button named New assistant that opens the wizard", async () => {
        renderList();

        await userEvent.click(screen.getByRole("button", { name: "New assistant" }));

        expect(screen.getByText("wizard")).toBeInTheDocument();
    });

    it("renders the pt-BR name and primary action", () => {
        setLocale("pt-BR");
        renderList();

        expect(screen.getByRole("heading", { level: 1, name: "Assistentes" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Novo assistente" })).toBeInTheDocument();
        expect(screen.queryByText(/agente/i)).not.toBeInTheDocument();
    });

    it("puts search and filters on their own row below the header", () => {
        const view = renderList();

        const header = view.container.querySelector("header.poph-al-head") as HTMLElement;
        const toolbar = view.container.querySelector(".poph-al-toolbar") as HTMLElement;
        expect(header.contains(toolbar)).toBe(false);
        expect(within(toolbar).getByRole("searchbox")).toBeInTheDocument();
        expect(within(toolbar).queryByRole("button", { name: "New assistant" })).toBeNull();
    });

    it("hides the primary action from people who cannot write", () => {
        window.sessionStorage.clear();
        prepareSession("read");
        renderList();

        expect(screen.getByRole("heading", { level: 1, name: "Assistants" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "New assistant" })).toBeNull();
    });

    it("hides the count and the toolbar when there are no assistants yet", () => {
        store.overview = overview([]);
        const view = renderList();

        expect(view.container.querySelector(".poph-al-head__count")).toBeNull();
        expect(view.container.querySelector(".poph-al-toolbar")).toBeNull();
        expect(screen.getByText("No assistants yet")).toBeInTheDocument();
    });
});
