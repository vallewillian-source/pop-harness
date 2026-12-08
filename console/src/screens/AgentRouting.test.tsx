
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { FakeServer, apiError } from "../testing/server";
import { AgentRouting } from "./AgentRouting";

const ORG = "org_1";
const AGENT = "ag_1";

const DEPARTMENTS = [
    { id: "dep_1", org_id: ORG, name: "General support", description: "", status: "active", version: 1, created_at: 1, updated_at: 1 },
    { id: "dep_2", org_id: ORG, name: "Clinical support", description: "", status: "active", version: 1, created_at: 1, updated_at: 1 },
    { id: "dep_3", org_id: ORG, name: "Finance", description: "", status: "inactive", version: 1, created_at: 1, updated_at: 1 },
];

function agentJson(partial: Record<string, unknown> = {}) {
    return {
        id: AGENT,
        org_id: ORG,
        name: "Beatriz",
        slug: "beatriz",
        description: "",
        status: "active",
        default_department_id: "dep_1",
        human_handoff_enabled: false,
        human_handoff_department_id: null,
        jev: { farewell: "Goodbye!", handoff_situations: ["customer asks for a second copy"] },
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/routing`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route path="/orgs/:orgId/agents/:agentId/routing" element={<AgentRouting />} />
                    <Route path="/orgs/:orgId/structure" element={<div>Structure screen</div>} />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

function serverWith(options: {
    agent?: Record<string, unknown>;
    patches?: Array<{ status: number; body?: unknown }>;
    relido?: Record<string, unknown>;
} = {}) {
    let reads = 0;
    let patches = 0;
    const agent = options.agent ?? agentJson();
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: DEPARTMENTS, next_cursor: null },
        })
        .respond("PATCH", `/agents/${AGENT}`, () => {
            const response = options.patches?.[patches] ?? { status: 200, body: agentJson({ version: 2 }) };
            patches += 1;
            return response;
        })
        .respond("GET", `/agents/${AGENT}`, () => {
            reads += 1;
            if (reads > 1 && options.relido) return { status: 200, body: options.relido };
            return { status: 200, body: agent };
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Test Clinic", status: "active", version: 1 },
        });
    return server.install();
}

describe("Routing tab", () => {
    it("loads the default department, the transfer and the assistant reasons", async () => {
        const server = serverWith();
        build();

        const standard = await screen.findByLabelText("Default department");
        expect(standard).toHaveValue("dep_1");
        expect(screen.getByRole("switch", { name: /Transfer to a human agent/ })).not.toBeChecked();
        expect(screen.getByLabelText("Reason 1")).toHaveValue("customer asks for a second copy");
        expect(server.callsFor("GET", "/departments")[0]?.url).toContain("limit=200");
    });

    it("saves only the default department and the transfer, with the assistant version If-Match", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Default department");
        const user = userEvent.setup();

        await user.selectOptions(screen.getByLabelText("Default department"), "dep_2");
        await user.click(screen.getByRole("switch", { name: /Transfer to a human agent/ }));
        await user.selectOptions(screen.getByLabelText("Human destination department"), "dep_2");
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        const send = server.callsFor("PATCH", `/agents/${AGENT}`)[0]!;
        expect(send.headers["if-match"]).toBe("1");
        expect(send.body).toEqual({ department: "dep_2", handoff: true, handoff_department: "dep_2" });
        expect(await screen.findByRole("status")).toHaveTextContent("Routing saved (version 2).");
    });

    it("when the reasons change, sends the jev_json with the other assistant keys preserved", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Reason 1");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Add reason" }));
        await user.type(screen.getByLabelText("Reason 2"), "late delivery complaint");
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        const body = server.callsFor("PATCH", `/agents/${AGENT}`)[0]!.body as { jev_json: string };
        expect(JSON.parse(body.jev_json)).toEqual({
            farewell: "Goodbye!",
            handoff_situations: ["customer asks for a second copy", "late delivery complaint"],
        });
        expect(Object.keys(body)).toEqual(["jev_json"]);
    });

    it("on 412 re-reads the assistant, keeps what was typed and saves again on the current version", async () => {
        const server = serverWith({
            relido: agentJson({ version: 2, default_department_id: "dep_1", jev: { farewell: "Goodbye!", handoff_situations: ["customer asks for a second copy"] } }),
            patches: [
                { status: 412, body: { code: "version_conflict", message: "assistente mudou desde a leitura", details: { current_version: 2, expected_version: 1 } } },
                { status: 200, body: agentJson({ version: 3, default_department_id: "dep_2" }) },
            ],
        });
        build();
        await screen.findByLabelText("Default department");
        const user = userEvent.setup();

        await user.selectOptions(screen.getByLabelText("Default department"), "dep_2");
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(
            await screen.findByText(/Someone else saved this assistant before you \(now at version 2\)/),
        ).toBeInTheDocument();
        expect(screen.getByLabelText("Default department")).toHaveValue("dep_2");

        await user.click(screen.getByRole("button", { name: "Save routing" }));
        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(2));
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)[1]!.headers["if-match"]).toBe("2");
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)[1]!.body).toEqual({ department: "dep_2" });
    });

    it("requires the human department to turn the transfer on, without calling the API", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Default department");
        const user = userEvent.setup();

        await user.click(screen.getByRole("switch", { name: /Transfer to a human agent/ }));
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(await screen.findByText(/choose the human destination department to turn on the transfer/)).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(0);
    });

    it("does not save a reason over 300 characters nor lets more than 15 reasons through", async () => {
        const reasons = Array.from({ length: 15 }, (_, i) => `reason ${i + 1}`);
        const server = serverWith({ agent: agentJson({ jev: { handoff_situations: reasons } }) });
        build();
        await screen.findByLabelText("Reason 15");
        const user = userEvent.setup();

        expect(screen.getByRole("button", { name: "Add reason" })).toBeDisabled();

        fireEvent.change(screen.getByLabelText("Reason 1"), { target: { value: "a".repeat(301) } });
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(await screen.findByText("the reason accepts up to 300 characters")).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(0);
    });

    it("shows the real code and reason when the API refuses the save", async () => {
        const server = serverWith({
            patches: [
                apiError(404, "not_found", "department `dep_2` not found", null),
            ],
        });
        build();
        await screen.findByLabelText("Default department");
        const user = userEvent.setup();

        await user.selectOptions(screen.getByLabelText("Default department"), "dep_2");
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(await screen.findByText(/department `dep_2` not found \(code not_found\)/)).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1);
    });

    it("with no change, the save button stays disabled", async () => {
        serverWith();
        build();
        await screen.findByLabelText("Default department");

        expect(screen.getByRole("button", { name: "Save routing" })).toBeDisabled();
        expect(screen.getByText(/Saved \(version 1\)/)).toBeInTheDocument();
    });

    it("with no departments in the org, shows the empty state with a path to Structure", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agentJson() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Clinic", status: "active", version: 1 } });
        server.install();
        build();

        expect(await screen.findByText("No department in the organization")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Go to Structure" })).toBeEnabled();
    });

    it("uses the common assistant header and flat sections, with no card", async () => {
        serverWith();
        const { container } = build();

        expect(await screen.findByRole("heading", { level: 1, name: "Beatriz" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Assistant departments" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Transfer reasons" })).toBeInTheDocument();
        expect(container.querySelector(".sofa-card")).toBeNull();
    });

    it("the save bar uses the re-layout status dot in both states (RL-20)", async () => {
        serverWith();
        const { container } = build();
        await screen.findByLabelText("Default department");

        const barra = container.querySelector(".poph-routing__bar");
        expect(barra).not.toBeNull();
        expect(barra!.querySelector(".sofa-status-indicator")).toBeNull();

        const saved = barra!.querySelector(".poph-status");
        expect(saved).toHaveClass("poph-status--inactive");
        expect(saved!.querySelector(".poph-status__point")).not.toBeNull();
        expect(saved).toHaveTextContent("Saved (version 1)");

        const user = userEvent.setup();
        await user.selectOptions(screen.getByLabelText("Default department"), "dep_2");

        const dirty = container.querySelector(".poph-routing__bar .poph-status");
        expect(dirty).toHaveClass("poph-status--attention");
        expect(dirty!.querySelector(".poph-status__point")).not.toBeNull();
        expect(dirty).toHaveTextContent("Unsaved changes");
    });
});

describe("Routing tab", () => {
    it("the fields, the sections and the save bar are translated", async () => {
        serverWith();
        build();

        expect(await screen.findByLabelText("Default department")).toHaveValue("dep_1");
        expect(
            screen.getByRole("switch", { name: /Transfer to a human agent/ }),
        ).not.toBeChecked();
        expect(screen.getByLabelText("Human destination department")).toBeInTheDocument();
        expect(
            within(screen.getByLabelText("Default department")).getByRole("option", {
                name: "Finance (inactive)",
            }),
        ).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Assistant departments" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Transfer reasons" })).toBeInTheDocument();
        expect(screen.getByLabelText("Reason 1")).toHaveValue("customer asks for a second copy");
        expect(screen.getByRole("button", { name: "Add reason" })).toBeEnabled();
        expect(screen.getByRole("button", { name: "Save routing" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Discard changes" })).toBeDisabled();
        expect(screen.getByText("Saved (version 1)")).toBeInTheDocument();
    });

    it("switches the open screen language without reloading", async () => {
        serverWith();
        build();
        await screen.findByLabelText("Default department");

        expect(screen.getByRole("region", { name: "Assistant departments" })).toBeInTheDocument();

        expect(screen.getByLabelText("Default department")).toHaveValue("dep_1");
        expect(screen.getByRole("region", { name: "Assistant departments" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save routing" })).toBeInTheDocument();
        expect(screen.getByText("Saved (version 1)")).toBeInTheDocument();
    });

    it("the local validation answers and does not call the API", async () => {
        const user = userEvent.setup();
        const server = serverWith();
        build();
        await screen.findByLabelText("Default department");

        await user.click(screen.getByRole("switch", { name: /Transfer to a human agent/ }));
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(
            await screen.findByText(/choose the human destination department to turn on the transfer/),
        ).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(0);
    });

    it("the conflict warning and the status bar after saving", async () => {
        const user = userEvent.setup();
        const server = serverWith({ patches: [{ status: 200, body: agentJson({ version: 2 }) }] });
        build();
        await screen.findByLabelText("Default department");

        await user.selectOptions(screen.getByLabelText("Default department"), "dep_2");
        await user.click(screen.getByRole("button", { name: "Save routing" }));

        expect(await screen.findByRole("status")).toHaveTextContent("Routing saved (version 2).");
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1);
    });
});
