
import { useEffect } from "react";
import { describe, expect, it } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { GuardChangesProvider, useGuardChanges } from "../components/GuardChanges";
import { FakeServer, apiError } from "../testing/server";
import { TabsAgent, HeaderAgent, type IdTabAgent } from "../components/TabsAgent";
import { Agents } from "./Agents";

const ORG = "org_1";

function agent(partial: Record<string, unknown> = {}) {
    return {
        id: "ag_1",
        org_id: ORG,
        name: "Beatriz",
        slug: "beatriz",
        status: "active",
        default_department_id: "dep_1",
        human_handoff_department_id: null,
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents`]}>
            <Routes>
                <Route path="/orgs/:orgId/agents" element={<Agents />} />
            </Routes>
        </MemoryRouter>,
    );
}

function serverWith(items: unknown[]) {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "dep_1",
                        org_id: ORG,
                        name: "Front desk",
                        description: "",
                        status: "active",
                        version: 1,
                        created_at: 1,
                        updated_at: 1,
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items, next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Example Dentistry" },
        })
        .install();
}

function Destination() {
    const local = useLocation();
    return <output data-testid="path">{local.pathname}</output>;
}

function EditPending() {
    const guard = useGuardChanges();
    useEffect(() => {
        guard.register({ dirty: true, save: async () => true });
    }, [guard]);
    return null;
}

function path(): string | null {
    return screen.getByTestId("path").textContent;
}

function buildTabs(active: IdTabAgent = "instructions", options: { dirty?: boolean } = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/ag_1/instructions`]}>
            <GuardChangesProvider>
                {options.dirty ? <EditPending /> : null}
                <TabsAgent org={ORG} agent="ag_1" active={active} />
                <Destination />
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

function buildHeader() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/ag_1/instructions`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route
                        path="*"
                        element={
                            <>
                                <HeaderAgent
                                    org={ORG}
                                    name="Beatriz"
                                    slug="beatriz"
                                    situation="active"
                                    organization="Example Dentistry"
                                    description="model, knowledge base search and gates"
                                />
                                <Destination />
                            </>
                        }
                    />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

describe("Assistants", () => {
    it("lists the organization assistants with the default department resolved", async () => {
        serverWith([agent(), agent({ id: "ag_2", name: "Triage", slug: "triage", default_department_id: null })]);
        build();

        expect(await screen.findByText("Beatriz")).toBeInTheDocument();
        expect(screen.getByText("Triage")).toBeInTheDocument();
        expect(screen.getByText("Front desk")).toBeInTheDocument();
        expect(screen.getByText(/Example Dentistry/)).toBeInTheDocument();
        expect(screen.getAllByRole("button", { name: "Open instructions" })).toHaveLength(2);
    });

    it("the empty state says where to create an assistant, without offering CRUD that does not exist yet", async () => {
        serverWith([]);
        build();

        expect(await screen.findByText("No assistant in this organization")).toBeInTheDocument();
        expect(screen.getByText(/poph assistant create/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "New assistant" })).toBeNull();
    });

    it("an API failure shows the error state and the button repeats the request", async () => {
        const user = userEvent.setup();
        let fail = true;
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, () =>
                fail
                    ? apiError(500, "internal_error", "the instance failed")
                    : { status: 200, body: { items: [agent()], next_cursor: null } },
            )
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Exemplo" } })
            .install();
        build();

        expect(await screen.findByText("Could not load the assistants")).toBeInTheDocument();
        fail = false;
        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(screen.getByText("Beatriz")).toBeInTheDocument());
    });
});

describe("AssistantTabs (RL-09)", () => {
    it("shows the six tabs in the TASKS order and marks the active one", () => {
        buildTabs();

        const tabs = screen.getAllByRole("tab").map((tab) => tab.textContent);
        expect(tabs).toEqual([
            "Instructions",
            "Knowledge base",
            "Files",
            "Routing",
            "Integrations",
            "Model and Jev",
            "Test chat",
        ]);
        expect(screen.queryByRole("tab", { name: "Products" })).toBeNull();

        const active = screen.getByRole("tab", { name: "Instructions" });
        expect(active).toHaveAttribute("aria-selected", "true");
        expect(active).toHaveAttribute("aria-current", "page");
        expect(screen.getByRole("tablist", { name: "Assistant sections" })).toBeInTheDocument();
    });

    it("each tab goes to the real assistant route", async () => {
        const user = userEvent.setup();
        buildTabs();

        await user.click(screen.getByRole("tab", { name: "Files" }));
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/files`);

        await user.click(screen.getByRole("tab", { name: "Integrations" }));
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/integrations`);

        await user.click(screen.getByRole("tab", { name: "Model and Jev" }));
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/model-jev`);

        await user.click(screen.getByRole("tab", { name: "Test chat" }));
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/test-chat`);
    });

    it("the Test chat tab is reachable and actionable with the keyboard alone", async () => {
        const user = userEvent.setup();
        buildTabs();

        await user.tab();
        expect(screen.getByRole("tab", { name: "Instructions" })).toHaveFocus();

        await user.keyboard("{End}");
        const last = screen.getByRole("tab", { name: "Test chat" });
        expect(last).toHaveFocus();
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/instructions`);

        await user.keyboard("{Enter}");
        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/test-chat`);
    });

    it("switching tab with pending changes stops at the guard and does not leave the screen", async () => {
        const user = userEvent.setup();
        buildTabs("instructions", { dirty: true });

        await user.click(screen.getByRole("tab", { name: "Routing" }));

        expect(path()).toBe(`/orgs/${ORG}/agents/ag_1/instructions`);
        expect(await screen.findByText(/unsaved changes/i)).toBeInTheDocument();
    });
});

describe("AssistantHeader (RL-09)", () => {
    it("shows the organization, name, status and slug, and goes back to the assistant list", async () => {
        const user = userEvent.setup();
        buildHeader();

        expect(screen.getByText("Assistant · Example Dentistry")).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "Beatriz" })).toBeInTheDocument();
        expect(screen.getByText("Active")).toBeInTheDocument();
        expect(screen.getByText("beatriz")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Back to assistants" }));
        expect(path()).toBe(`/orgs/${ORG}/agents`);
    });
});
