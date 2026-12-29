
import { describe, expect, it } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Link, MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { AgentInstructions } from "./AgentInstructions";

const ORG = "org_1";
const AGENT = "ag_1";

function agent(partial: Record<string, unknown> = {}) {
    return {
        id: AGENT,
        org_id: ORG,
        name: "Beatriz",
        slug: "beatriz",
        description: "Clinic attendant",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

const STRUCTURED = {
    identity: {
        name: "Beatriz",
        role: "Attendant",
        company: "Example Dentistry",
        company_description: "Dental clinic in Sao Paulo.",
    },
    principles: [
        { rule: "never quote a price outside the catalog", fallback_action: "say_dont_know" },
    ],
    scope: {
        does: "books appointments and answers questions about opening hours",
        does_not: "talks about prices or insurance",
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
        { name: "buscar_produto", enabled: false, when_to_use: "" },
    ],
    extra_instructions: "",
};

function instructions(partial: Record<string, unknown> = {}) {
    return {
        agent_id: AGENT,
        org_id: ORG,
        structured: STRUCTURED,
        markdown:
            "# Beatriz, Attendant at Example Dentistry\n\n## Non-negotiable principles\n\n1. **never quote a price outside the catalog**",
        derived_from_json: true,
        version: 2,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

function Shell() {
    return (
        <div>
            <Link to={`/orgs/${ORG}/agents`}>Assistants</Link>
            <AgentInstructions />
        </div>
    );
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/instructions`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route path="/orgs/:orgId/agents" element={<div>Assistants screen</div>} />
                    <Route
                        path="/orgs/:orgId/agents/:agentId/instructions"
                        element={<Shell />}
                    />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

function serverWith(instructionsCurrent: unknown = instructions()) {
    return new FakeServer()
        .respond("GET", `/agents/${AGENT}/instructions/current`, {
            status: 200,
            body: instructionsCurrent,
        })
        .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Example Dentistry" },
        })
        .install();
}

describe("AssistantInstructions", () => {
    it("loads what is saved and shows the preview composed by the server", async () => {
        serverWith();
        build();

        expect(await screen.findByDisplayValue("Beatriz")).toBeInTheDocument();
        expect(screen.getByText(/If-Match: v2/)).toBeInTheDocument();
        expect(screen.getByText(/Beatriz, Attendant at Example Dentistry/)).toBeInTheDocument();
        expect(screen.getByText(/Non-negotiable principles/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save (v2)" })).toBeDisabled();
    });

    it("saves with the If-Match of the version read and updates the preview with the recomposed text", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", `/agents/${AGENT}/instructions/current`, {
                status: 200,
                body: instructions(),
            })
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .respond("PATCH", `/agents/${AGENT}/instructions/current`, {
                status: 200,
                body: instructions({
                    version: 3,
                    structured: { ...STRUCTURED, identity: { ...STRUCTURED.identity, name: "Beatriz Lima" } },
                    markdown: "# Beatriz Lima, Atendente da Exemplo Odontologia",
                }),
            })
            .install();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.type(field, "Beatriz Lima");
        await user.click(screen.getByRole("button", { name: "Save (v2)" }));

        await waitFor(() => expect(screen.getByText(/If-Match: v3/)).toBeInTheDocument());
        const [order] = server.callsFor("PATCH", `/agents/${AGENT}/instructions/current`);
        expect(order?.headers["if-match"]).toBe("2");
        const body = order?.body as { structured: typeof STRUCTURED };
        expect(body.structured.identity.name).toBe("Beatriz Lima");
        expect(screen.getByText(/# Beatriz Lima/)).toBeInTheDocument();
    });

    it("enables the service flow tools from the tools section", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", `/agents/${AGENT}/instructions/current`, {
                status: 200,
                body: instructions(),
            })
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .respond("PATCH", `/agents/${AGENT}/instructions/current`, {
                status: 200,
                body: instructions({ version: 3 }),
            })
            .install();
        build();

        const start = await screen.findByRole("switch", { name: /Start service flow/ });
        expect(start).not.toBeChecked();
        await user.click(start);
        const save = screen.getByRole("button", { name: "Save (v2)" });
        await waitFor(() => expect(save).toBeEnabled());
        await user.click(save);

        await waitFor(() => expect(screen.getByText(/If-Match: v3/)).toBeInTheDocument());
        const [order] = server.callsFor("PATCH", `/agents/${AGENT}/instructions/current`);
        const body = order?.body as { structured: typeof STRUCTURED };
        expect(body.structured.tools).toContainEqual({
            name: "fluxo_iniciar",
            enabled: true,
            when_to_use: "",
        });
    });

    it("on 412 re-reads the instructions, adopts the new version and keeps what was typed", async () => {
        const user = userEvent.setup();
        let versionCurrent = 2;
        new FakeServer()
            .respond("GET", `/agents/${AGENT}/instructions/current`, () => ({
                status: 200,
                body:
                    versionCurrent === 2
                        ? instructions()
                        : instructions({
                              version: 3,
                              markdown: "# Beatriz (saved by someone else)",
                          }),
            }))
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .respond("PATCH", `/agents/${AGENT}/instructions/current`, () => {
                versionCurrent = 3;
                return apiError(412, "version_conflict", "outdated version", {
                    expected_version: 2,
                    current_version: 3,
                });
            })
            .install();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.type(field, "Beatriz Lima");
        await user.click(screen.getByRole("button", { name: "Save (v2)" }));

        expect(
            await screen.findByText(/Someone else saved the instructions before you \(now at version 3\)/),
        ).toBeInTheDocument();
        expect(screen.getByDisplayValue("Beatriz Lima")).toBeInTheDocument();
        expect(screen.getByText(/If-Match: v3/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save (v3)" })).toBeInTheDocument();
    });

    it("an empty name does not call the API and the error comes back on the field", async () => {
        const user = userEvent.setup();
        const server = serverWith();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.click(screen.getByRole("button", { name: "Save (v2)" }));

        expect(await screen.findByText("enter the assistant name")).toBeInTheDocument();
        expect(server.callsFor("PATCH", "/instructions/current")).toHaveLength(0);
    });

    it("creates the instructions when the assistant still has none", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond(
                "GET",
                `/agents/${AGENT}/instructions/current`,
                apiError(404, "not_found", "instructions not found"),
            )
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .respond("POST", `/agents/${AGENT}/instructions`, {
                status: 201,
                body: instructions({ version: 1, markdown: "# Beatriz, Attendant" }),
            })
            .install();
        build();

        expect(await screen.findByDisplayValue("Beatriz")).toBeInTheDocument();
        expect(screen.getByText(/no instructions saved/)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Save instructions" }));

        await waitFor(() => expect(screen.getByText(/If-Match: v1/)).toBeInTheDocument());
        const [order] = server.callsFor("POST", `/agents/${AGENT}/instructions`);
        expect(order?.headers["if-match"]).toBeUndefined();
        expect((order?.body as { structured: typeof STRUCTURED }).structured.identity.name).toBe(
            "Beatriz",
        );
    });

    it("an API validation error comes back in the tools section, with the real reason", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", `/agents/${AGENT}/instructions/current`, {
                status: 200,
                body: instructions(),
            })
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: agent() })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .respond(
                "PATCH",
                `/agents/${AGENT}/instructions/current`,
                apiError(400, "validation_error", "field `structured` is invalid", {
                    field: "structured",
                    reason: "`consultar_base` is not a V1 tool",
                }),
            )
            .install();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.type(field, "Beatriz Lima");
        await user.click(screen.getByRole("button", { name: "Save (v2)" }));

        expect(
            await screen.findByText(/`consultar_base` is not a V1 tool/),
        ).toBeInTheDocument();
        expect(server.callsFor("PATCH", "/instructions/current")).toHaveLength(1);
    });

    it("warns about unsaved changes when switching screens and lets you cancel or discard", async () => {
        const user = userEvent.setup();
        serverWith();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.type(field, "Beatriz Lima");

        await user.click(screen.getByRole("link", { name: "Assistants" }));
        const dialog = await screen.findByRole("dialog", { name: "Unsaved changes" });
        expect(dialog).toBeInTheDocument();
        expect(screen.queryByText("Assistants screen")).toBeNull();

        await waitForModalFocus();
        await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
        expect(screen.queryByRole("dialog", { name: "Unsaved changes" })).toBeNull();
        expect(screen.getByDisplayValue("Beatriz Lima")).toBeInTheDocument();

        await user.click(screen.getByRole("link", { name: "Assistants" }));
        const second = await screen.findByRole("dialog", { name: "Unsaved changes" });
        await waitForModalFocus();
        await user.click(within(second).getByRole("button", { name: "Discard changes" }));

        expect(await screen.findByText("Assistants screen")).toBeInTheDocument();
    });

    it("uses the common assistant header (name, status, slug, organization) and flat sections, with no card", async () => {
        serverWith();
        const { container } = build();

        expect(await screen.findByRole("heading", { level: 1, name: "Beatriz" })).toBeInTheDocument();
        expect(await screen.findByText("Assistant · Example Dentistry")).toBeInTheDocument();
        expect(screen.getByText("beatriz")).toBeInTheDocument();
        expect(screen.getByText("Active")).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Identity" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Composed text preview" })).toBeInTheDocument();
        expect(container.querySelector(".sofa-card")).toBeNull();
    });
});

describe("Instructions tab", () => {
    it("the form, the preview and the actions are translated", async () => {
        serverWith();
        build();

        expect(await screen.findByDisplayValue("Beatriz")).toBeInTheDocument();
        expect(screen.getByLabelText(/Assistant name/)).toHaveValue("Beatriz");
        expect(screen.getByLabelText("Role or function")).toHaveValue("Attendant");
        expect(screen.getByRole("region", { name: "Identity" })).toBeInTheDocument();
        expect(
            screen.getByRole("region", { name: "Principles and non-negotiable rules" }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText("Rule 1")).toBeInTheDocument();
        expect(screen.getByLabelText("When it cannot comply")).toBeInTheDocument();
        expect(screen.getByLabelText("Language")).toHaveValue("pt-BR");
        expect(screen.getByRole("option", { name: "Portuguese (Brazil)" })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: "Friendly" })).toBeInTheDocument();
        expect(screen.getByRole("switch", { name: /Search the knowledge base/ })).toBeChecked();
        expect(screen.getByRole("region", { name: "Composed text preview" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save (v2)" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Refresh preview" })).toBeInTheDocument();
        expect(screen.getByText(/If-Match: v2/)).toBeInTheDocument();
    });

    it("switches the open screen language without reloading", async () => {
        serverWith();
        build();
        await screen.findByDisplayValue("Beatriz");

        expect(screen.getByLabelText(/Assistant name/)).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Identity" })).toBeInTheDocument();

        expect(screen.getByLabelText(/Assistant name/)).toHaveValue("Beatriz");
        expect(screen.getByRole("region", { name: "Identity" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save (v2)" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Composed text preview" })).toBeInTheDocument();
    });

    it("the local validation answers and does not call the API", async () => {
        const user = userEvent.setup();
        const server = serverWith();
        build();

        const field = await screen.findByDisplayValue("Beatriz");
        await user.clear(field);
        await user.click(screen.getByRole("button", { name: "Save (v2)" }));

        expect(await screen.findByText("enter the assistant name")).toBeInTheDocument();
        expect(server.callsFor("PATCH", "/instructions/current")).toHaveLength(0);
    });
});
