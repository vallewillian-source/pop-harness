import { describe, expect, it } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { FakeServer } from "../../testing/server";
import { AgentWizard } from "./AgentWizard";

const ORG = "org_1";

function department() {
    return {
        id: "dep_1",
        org_id: ORG,
        name: "Recepção",
        description: "",
        status: "active",
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function group() {
    return {
        id: "grp_1",
        org_id: ORG,
        name: "Políticas e horários",
        description: "",
        status: "active",
        version: 1,
        created_at: 1,
        updated_at: 1,
        agents: ["ag_1"],
    };
}

function agent() {
    return {
        id: "ag_1",
        org_id: ORG,
        name: "Sofia",
        slug: "sofia",
        description: "",
        status: "active",
        default_department_id: "dep_1",
        human_handoff_department_id: null,
        provider: "antigravity2api",
        model: "gemini-3.8-flash-tiered",
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function created() {
    return {
        ...agent(),
        id: "ag_new",
        name: "Bia Atendente",
        slug: "bia-atendente",
        version: 1,
    };
}

function server() {
    return new FakeServer()
        .respond("POST", `/agents/ag_new/knowledge/grp_1`, {
            status: 204,
        })
        .respond("POST", `/agents/ag_new/instructions`, {
            status: 201,
            body: {
                agent_id: "ag_new",
                org_id: ORG,
                structured: {},
                markdown: "",
                derived_from_json: true,
                version: 1,
                created_at: 1,
                updated_at: 1,
            },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/agents`, {
            status: 201,
            body: created(),
        })
        .respond("GET", `/knowledge/grp_1/items`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
            status: 200,
            body: { items: [group()], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: [department()], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [agent()], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Clínica Aurora" },
        })
        .install();
}

function build(path = `/orgs/${ORG}/agents/new`) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/agents/new" element={<AgentWizard />} />
                <Route
                    path="/orgs/:orgId/agents/:agentId/test-chat"
                    element={<p>tela de teste</p>}
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/instructions"
                    element={<p>tela de instruções</p>}
                />
                <Route path="/orgs/:orgId/agents" element={<p>lista de agentes</p>} />
            </Routes>
        </MemoryRouter>,
    );
}

async function goToReview(user: ReturnType<typeof userEvent.setup>, selectGroup = false) {
    await user.type(await screen.findByLabelText(/Nome do agente/), "Bia Atendente");
    await screen.findByRole("option", { name: "Recepção" });
    await user.selectOptions(screen.getByLabelText(/Setor padrão/), "dep_1");
    await user.click(screen.getByRole("button", { name: /Próximo: Como ele fala/ }));
    await user.click(screen.getByRole("button", { name: /Próximo: O que ele sabe/ }));
    if (selectGroup) {
        await user.click(
            await screen.findByRole("checkbox", { name: /Políticas e horários/ }),
        );
    }
    await user.click(screen.getByRole("button", { name: /Próximo: Revisar e criar/ }));
}

describe("AgentWizard", () => {
    it("blocks moving forward without name and department", async () => {
        server();
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: /Próximo: Como ele fala/ }));

        expect(screen.getByText("Informe pelo menos 3 caracteres.")).toBeInTheDocument();
        expect(screen.getByText("Escolha o setor padrão.")).toBeInTheDocument();
        expect(screen.getByText("Quem é este agente?")).toBeInTheDocument();
    });

    it("walks the identity through to the step 4 review", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToReview(user);

        expect(screen.getByText("Tudo certo para criar")).toBeInTheDocument();
        expect(
            screen.getByText("Bia Atendente", { selector: ".poph-wz-review__value" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Recepção", { selector: ".poph-wz-summary__value" }),
        ).toBeInTheDocument();
    });

    it("applies the Clinic template from the URL", async () => {
        server();
        const user = userEvent.setup();
        build(`/orgs/${ORG}/agents/new?modelo=clinica`);

        await user.type(await screen.findByLabelText(/Nome do agente/), "Bia Atendente");
        await user.selectOptions(
            screen.getByLabelText(/Setor padrão/),
            "dep_1",
        );
        await user.click(screen.getByRole("button", { name: /Próximo: Como ele fala/ }));

        expect(screen.getByRole("radio", { name: "Acolhedor" })).toBeChecked();
        expect(screen.getByLabelText("O que ele faz")).toHaveValue(
            "Responde dúvidas sobre especialidades, valores particulares e convênios, e ajuda a agendar consultas.",
        );
    });

    it("creates the assistant, saves instructions, links the group and opens the test screen", async () => {
        const fake = server();
        const user = userEvent.setup();
        build();

        await goToReview(user, true);
        expect(screen.getByText("Políticas e horários (0)")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Criar e testar" }));

        expect(await screen.findByText("tela de teste")).toBeInTheDocument();

        const create = fake.calls.find(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith(`/orgs/${ORG}/agents`),
        );
        expect(create?.body).toMatchObject({
            name: "Bia Atendente",
            department: "dep_1",
            provider: "antigravity2api",
            model: "gemini-3.8-flash-tiered",
        });

        const instructions = fake.calls.find(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith("/agents/ag_new/instructions"),
        );
        expect(instructions?.body).toMatchObject({
            structured: {
                identity: { name: "Bia Atendente", company: "Clínica Aurora" },
                tone: { language: "pt-BR" },
            },
        });

        const link = fake.calls.find(
            (call) => call.method === "POST" && call.url.includes("/knowledge/grp_1"),
        );
        expect(link).toBeDefined();
    });

    it("shows the server error when creation fails", async () => {
        new FakeServer()
            .respond("GET", `/knowledge/grp_1/items`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
                status: 200,
                body: { items: [group()], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department()], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [agent()], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Clínica Aurora" },
            })
            .respond("POST", `/admin/v1/orgs/${ORG}/agents`, {
                status: 422,
                body: {
                    code: "validation",
                    message: "já existe um agente com este slug",
                    details: null,
                },
            })
            .install();
        const user = userEvent.setup();
        build();

        await goToReview(user);
        await user.click(screen.getByRole("button", { name: "Criar e testar" }));

        expect(await screen.findByText("Não consegui criar o agente")).toBeInTheDocument();
        expect(screen.getByText(/já existe um agente com este slug/)).toBeInTheDocument();
        await waitFor(() =>
            expect(
                screen.getByRole("button", { name: "Criar e testar" }),
            ).toBeEnabled(),
        );
    });
});
