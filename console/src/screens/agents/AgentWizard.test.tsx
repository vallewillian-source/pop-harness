import { describe, expect, it } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { FakeServer } from "../../testing/server";
import { forceLocale } from "../../i18n";
import { flatCatalogs } from "../../i18n/catalog";
import { promptTextOf } from "../../i18n/prompt";
import { AgentWizard } from "./AgentWizard";

const ORG = "org_1";

function department() {
    return {
        id: "dep_1",
        org_id: ORG,
        name: "Front desk",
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
        name: "Policies and hours",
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

function capabilities(configured: boolean, searchReady: boolean = true) {
    return {
        llm: { configured, default_model: "gemini-3.8-flash-tiered" },
        search: { ready: searchReady },
        handoff: { native_tool: true },
        contacts: { available: true },
    };
}

function server(
    options: {
        configured?: boolean;
        orgDescription?: string;
        searchReady?: boolean;
    } = {},
) {
    const configured = options.configured ?? true;
    const orgDescription = options.orgDescription ?? "";
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
            status: 200,
            body: capabilities(configured, options.searchReady ?? true),
        })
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
            body: {
                id: ORG,
                name: "Aurora Clinic",
                config:
                    orgDescription === "" ? {} : { description: orgDescription },
            },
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
                    element={<p>test screen</p>}
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/instructions"
                    element={<p>instructions screen</p>}
                />
                <Route path="/orgs/:orgId/agents" element={<p>assistant list</p>} />
            </Routes>
        </MemoryRouter>,
    );
}

async function goToSpeech(user: ReturnType<typeof userEvent.setup>) {
    await user.type(await screen.findByLabelText(/Assistant name/), "Bia Atendente");
    await screen.findByRole("option", { name: "Front desk" });
    await user.selectOptions(screen.getByLabelText(/Default department/), "dep_1");
    await user.click(screen.getByRole("button", { name: /Next: How it speaks/ }));
}

async function goToReview(user: ReturnType<typeof userEvent.setup>, selectGroup = false) {
    await user.type(await screen.findByLabelText(/Assistant name/), "Bia Atendente");
    await screen.findByRole("option", { name: "Front desk" });
    await user.selectOptions(screen.getByLabelText(/Default department/), "dep_1");
    await user.click(screen.getByRole("button", { name: /Next: How it speaks/ }));
    await user.click(screen.getByRole("button", { name: /Next: What it knows/ }));
    if (selectGroup) {
        await user.click(
            await screen.findByRole("checkbox", { name: /Policies and hours/ }),
        );
    }
    await user.click(screen.getByRole("button", { name: /Next: Review and create/ }));
}

describe("AgentWizard", () => {
    it("blocks moving forward without name and department", async () => {
        server();
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: /Next: How it speaks/ }));

        expect(screen.getByText("Enter at least 3 characters.")).toBeInTheDocument();
        expect(screen.getByText("Choose the default department.")).toBeInTheDocument();
        expect(screen.getByText("Who is this assistant?")).toBeInTheDocument();
    });

    it("walks the identity through to the step 4 review", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToReview(user);

        expect(screen.getByText("Ready to create")).toBeInTheDocument();
        expect(
            screen.getByText("Bia Atendente", { selector: ".poph-wz-review__value" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Front desk", { selector: ".poph-wz-summary__value" }),
        ).toBeInTheDocument();
    });

    it("applies the Clinic template from the URL", async () => {
        server();
        const user = userEvent.setup();
        build(`/orgs/${ORG}/agents/new?modelo=clinica`);

        await user.type(await screen.findByLabelText(/Assistant name/), "Bia Atendente");
        await user.selectOptions(
            screen.getByLabelText(/Default department/),
            "dep_1",
        );
        await user.click(screen.getByRole("button", { name: /Next: How it speaks/ }));

        expect(screen.getByRole("radio", { name: "Welcoming" })).toBeChecked();
        expect(screen.getByLabelText("What it does")).toHaveValue(
            promptTextOf("en").templates.clinic.does,
        );
        expect(screen.getByLabelText(/Reply language/)).toHaveValue("en");
    });

    it("starts in the screen language on the speech step", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToSpeech(user);

        expect(screen.getByLabelText(/Reply language/)).toHaveValue("en");
    });

    it("gives the Portuguese template in the English UI for a pt-BR reply", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToSpeech(user);
        await user.selectOptions(screen.getByLabelText(/Reply language/), "pt-BR");
        await user.click(screen.getByRole("button", { name: /Clinic/ }));

        expect(screen.getByLabelText("What it does")).toHaveValue(
            promptTextOf("pt-BR").templates.clinic.does,
        );
        expect(screen.getByLabelText("What it does not do")).toHaveValue(
            promptTextOf("pt-BR").templates.clinic.doesNot,
        );
        expect(screen.getByLabelText(/Reply language/)).toHaveValue("pt-BR");
    });

    it("gives the English template in the Portuguese UI for an en reply", async () => {
        forceLocale("pt-BR");
        server();
        const user = userEvent.setup();
        build();
        const pt = flatCatalogs["pt-BR"];

        await user.type(
            await screen.findByLabelText(new RegExp(pt["agentWizard.nameLabel"])),
            "Bia Atendente",
        );
        await screen.findByRole("option", { name: "Front desk" });
        await user.selectOptions(
            screen.getByLabelText(new RegExp(pt["agentWizard.departmentLabel"])),
            "dep_1",
        );
        const nextPrefix = pt["agentWizard.next"].split("{")[0] ?? "";
        const nextButton = screen
            .getAllByRole("button")
            .find((button) => (button.textContent ?? "").startsWith(nextPrefix));
        expect(nextButton).toBeDefined();
        await user.click(nextButton as HTMLElement);

        const language = await screen.findByLabelText(
            new RegExp(pt["agentWizard.languageLabel"]),
        );
        await user.selectOptions(language, "en");
        await user.click(
            screen.getByRole("button", { name: new RegExp(pt["agentWizard.tplClinic"]) }),
        );

        expect(screen.getByLabelText(new RegExp(pt["agentWizard.doesLabel"]))).toHaveValue(
            promptTextOf("en").templates.clinic.does,
        );
        expect(screen.getByLabelText(new RegExp(pt["agentWizard.doesNotLabel"]))).toHaveValue(
            promptTextOf("en").templates.clinic.doesNot,
        );
        expect(language).toHaveValue("en");
    });

    it("keeps the chosen language when a template is applied", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToSpeech(user);
        const language = screen.getByLabelText(/Reply language/);
        await user.selectOptions(language, "en");
        await user.click(screen.getByRole("button", { name: /Store/ }));

        expect(language).toHaveValue("en");
        expect(screen.getByLabelText("What it does")).toHaveValue(
            promptTextOf("en").templates.store.does,
        );
        expect(screen.getByLabelText("What it does not do")).toHaveValue(
            promptTextOf("en").templates.store.doesNot,
        );
    });

    it("swaps untouched template text when the language changes", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToSpeech(user);
        await user.click(screen.getByRole("button", { name: /Clinic/ }));
        await user.selectOptions(screen.getByLabelText(/Reply language/), "pt-BR");

        expect(screen.getByLabelText("What it does")).toHaveValue(
            promptTextOf("pt-BR").templates.clinic.does,
        );
        expect(screen.getByLabelText("What it does not do")).toHaveValue(
            promptTextOf("pt-BR").templates.clinic.doesNot,
        );
    });

    it("keeps edited text when the language changes", async () => {
        server();
        const user = userEvent.setup();
        build();

        await goToSpeech(user);
        await user.click(screen.getByRole("button", { name: /Clinic/ }));
        const does = screen.getByLabelText("What it does");
        await user.clear(does);
        await user.type(does, "Edited text.");
        await user.selectOptions(screen.getByLabelText(/Reply language/), "pt-BR");

        expect(screen.getByLabelText("What it does")).toHaveValue("Edited text.");
        expect(screen.getByLabelText("What it does not do")).toHaveValue(
            promptTextOf("pt-BR").templates.clinic.doesNot,
        );
    });

    it("creates the assistant, saves instructions, links the group and opens the test screen", async () => {
        const fake = server({ orgDescription: "Aurora Clinic in Lisbon." });
        const user = userEvent.setup();
        build();

        await goToReview(user, true);
        expect(screen.getByText("Policies and hours (0)")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Create and test" }));

        expect(await screen.findByText("test screen")).toBeInTheDocument();

        const create = fake.calls.find(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith(`/orgs/${ORG}/agents`),
        );
        expect(create?.body).toMatchObject({
            name: "Bia Atendente",
            department: "dep_1",
        });
        expect(create?.body).not.toHaveProperty("provider");
        expect(create?.body).not.toHaveProperty("model");

        const instructions = fake.calls.find(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith("/agents/ag_new/instructions"),
        );
        expect(instructions?.body).toMatchObject({
            structured: {
                identity: {
                    name: "Bia Atendente",
                    company: "Aurora Clinic",
                    company_description: "Aurora Clinic in Lisbon.",
                },
                tone: { language: "en" },
            },
        });

        const link = fake.calls.find(
            (call) => call.method === "POST" && call.url.includes("/knowledge/grp_1"),
        );
        expect(link).toBeDefined();
    });

    it("creates the assistant in pt-BR on a Portuguese screen", async () => {
        forceLocale("pt-BR");
        const fake = server();
        const user = userEvent.setup();
        build();
        const pt = flatCatalogs["pt-BR"];
        const nextPrefix = pt["agentWizard.next"].split("{")[0] ?? "";

        await user.type(
            await screen.findByLabelText(new RegExp(pt["agentWizard.nameLabel"])),
            "Bia Atendente",
        );
        await screen.findByRole("option", { name: "Front desk" });
        await user.selectOptions(
            screen.getByLabelText(new RegExp(pt["agentWizard.departmentLabel"])),
            "dep_1",
        );

        async function clickNext() {
            const nextButton = screen
                .getAllByRole("button")
                .find((button) => (button.textContent ?? "").startsWith(nextPrefix));
            expect(nextButton).toBeDefined();
            await user.click(nextButton as HTMLElement);
        }

        await clickNext();

        const language = await screen.findByLabelText(
            new RegExp(pt["agentWizard.languageLabel"]),
        );
        expect(language).toHaveValue("pt-BR");

        await clickNext();
        await clickNext();

        await user.click(screen.getByRole("button", { name: pt["agentWizard.createAndTest"] }));

        expect(await screen.findByText("test screen")).toBeInTheDocument();

        const instructions = fake.calls.find(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith("/agents/ag_new/instructions"),
        );
        expect(instructions?.body).toMatchObject({
            structured: { tone: { language: "pt-BR" } },
        });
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
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: capabilities(true),
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Aurora Clinic" },
            })
            .respond("POST", `/admin/v1/orgs/${ORG}/agents`, {
                status: 422,
                body: {
                    code: "validation",
                    message: "an assistant with this slug already exists",
                    details: null,
                },
            })
            .install();
        const user = userEvent.setup();
        build();

        await goToReview(user);
        await user.click(screen.getByRole("button", { name: "Create and test" }));

        expect(await screen.findByText("Could not create the assistant")).toBeInTheDocument();
        expect(screen.getByText(/an assistant with this slug already exists/)).toBeInTheDocument();
        await waitFor(() =>
            expect(
                screen.getByRole("button", { name: "Create and test" }),
            ).toBeEnabled(),
        );
    });

    it("shows no AI warning when the server is configured", async () => {
        server({ configured: true });
        const user = userEvent.setup();
        build();

        await goToReview(user);

        expect(
            await screen.findByText("AI connected · Ready to test"),
        ).toBeInTheDocument();
        expect(screen.queryByText("Connect the AI to test")).not.toBeInTheDocument();
        expect(
            screen.queryByText("Search is not set up on this server"),
        ).not.toBeInTheDocument();
    });

    it("warns at review when the server AI is not configured, even with a modelled sibling", async () => {
        server({ configured: false });
        const user = userEvent.setup();
        build();

        await goToReview(user);

        expect(
            await screen.findByText("Connect the AI to test"),
        ).toBeInTheDocument();
        expect(screen.getByText(/not connected on this server/)).toBeInTheDocument();
        expect(
            screen.queryByText("AI connected · Ready to test"),
        ).not.toBeInTheDocument();
    });

    it("warns at review when search is not ready on the server", async () => {
        server({ searchReady: false });
        const user = userEvent.setup();
        build();

        await goToReview(user);

        expect(
            await screen.findByText("Search is not set up on this server"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Saved items will not be found until an administrator installs the search model.",
            ),
        ).toBeInTheDocument();
    });
});
