
import { afterEach, describe, expect, it } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { I18nProvider, setLocale } from "../i18n";

afterEach(() => {
    setLocale("en-US");
});
import { FakeServer, apiError } from "../testing/server";
import { AgentModelJev } from "./AgentModelJev";

const ORG = "org_1";
const AGENT = "ag_1";

function agentJson(partial: Record<string, unknown> = {}) {
    return {
        id: AGENT,
        org_id: ORG,
        name: "Beatriz",
        slug: "beatriz",
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_enabled: false,
        human_handoff_department_id: null,
        provider: "antigravity2api",
        model: "gemini-3.8-flash-tiered",
        temperature: null,
        max_output_tokens: null,
        max_context_tokens: 64000,
        grouping_window_ms: 2000,
        max_tool_rounds: 4,
        max_tool_calls_per_message: 10,
        rag_top_k: 3,
        rag_min_score: 0,
        jev: {
            farewell: "Goodbye!",
            situacoes_de_handoff: ["customer asks for a second copy"],
            gates: { g8: false },
        },
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

function build() {
    return render(
        <I18nProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/model-jev`]}>
                <GuardChangesProvider>
                    <Routes>
                        <Route path="/orgs/:orgId/agents/:agentId/model-jev" element={<AgentModelJev />} />
                        <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                        <Route path="/orgs/:orgId/agents/:agentId/routing" element={<div>Routing screen</div>} />
                    </Routes>
                </GuardChangesProvider>
            </MemoryRouter>
        </I18nProvider>,
    );
}

function serverWith(options: {
    agent?: Record<string, unknown>;
    patches?: Array<{ status: number; body?: unknown }>;
    relido?: Record<string, unknown>;
    readFailure?: boolean;
} = {}) {
    let reads = 0;
    let patches = 0;
    const agent = options.agent ?? agentJson();
    const server = new FakeServer()
        .respond("PATCH", `/agents/${AGENT}`, () => {
            const response = options.patches?.[patches] ?? { status: 200, body: agentJson({ version: 2 }) };
            patches += 1;
            return response;
        })
        .respond("GET", `/agents/${AGENT}`, () => {
            reads += 1;
            if (options.readFailure) return apiError(500, "internal", "falha simulada");
            if (reads > 1 && options.relido) return { status: 200, body: options.relido };
            return { status: 200, body: agent };
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Test Clinic", status: "active", version: 1 },
        });
    return server.install();
}

function patchBody(server: FakeServer, index = 0): Record<string, unknown> {
    return server.callsFor("PATCH", `/agents/${AGENT}`)[index]!.body as Record<string, unknown>;
}

describe("Model and Jev tab", () => {
    it("loads the model, the RAG and the gates and shows what is inherited from the server", async () => {
        serverWith();
        build();

        expect(await screen.findByLabelText("Provider")).toHaveValue("antigravity2api");
        expect(screen.getByLabelText("Model")).toHaveValue("gemini-3.8-flash-tiered");
        expect(screen.getByLabelText("Temperature")).toHaveValue("");
        expect(screen.getByLabelText("Temperature")).toHaveAttribute("placeholder", "inherits server default");
        expect(screen.getByLabelText("Max output tokens")).toHaveAttribute(
            "placeholder",
            "inherits server default",
        );
        expect(screen.getByLabelText("Retrieved chunks (top-k)")).toHaveValue("3");
        expect(screen.getByLabelText("G8 · Did the customer end the conversation?")).toHaveValue("disabled");
        expect(screen.getByLabelText("G3 · Needs knowledge base, product, or neither?")).toHaveValue("inherit");
        expect(screen.getByText(/situacoes_de_handoff/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save model and Jev" })).toBeDisabled();

        expect(screen.getByRole("heading", { level: 1, name: "Beatriz" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Language model" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Jev: decision gates" })).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).not.toBeInTheDocument();
    });

    it("saves only what changed in the model and in the RAG, with the version If-Match", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Model");
        const user = userEvent.setup();

        await user.clear(screen.getByLabelText("Model"));
        await user.type(screen.getByLabelText("Model"), "gemini-3.8-flash-high");
        await user.clear(screen.getByLabelText("Retrieved chunks (top-k)"));
        await user.type(screen.getByLabelText("Retrieved chunks (top-k)"), "5");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        const send = server.callsFor("PATCH", `/agents/${AGENT}`)[0]!;
        expect(send.headers["if-match"]).toBe("1");
        expect(send.body).toEqual({ model: "gemini-3.8-flash-high", rag_top_k: 5 });
        expect(await screen.findByRole("status")).toHaveTextContent("Model and Jev saved (version 2)");
    });

    it("turning a gate on sends the jev_json with the farewell, the reasons and unknown keys preserved", async () => {
        const server = serverWith({
            agent: agentJson({
                jev: {
                    farewell: "Goodbye!",
                    situacoes_de_handoff: ["customer asks for a second copy"],
                    response_safe: "I will confirm and get back to you.",
                    g7_action: "registrar",
                    unknown_key: 7,
                    gates: { g8: false },
                },
            }),
        });
        build();
        await screen.findByLabelText("G2 · Wait for more messages or reply now?");
        const user = userEvent.setup();

        await user.selectOptions(screen.getByLabelText("G2 · Wait for more messages or reply now?"), "enabled");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        const body = patchBody(server);
        expect(Object.keys(body)).toEqual(["jev_json"]);
        expect(JSON.parse(body.jev_json as string)).toEqual({
            farewell: "Goodbye!",
            situacoes_de_handoff: ["customer asks for a second copy"],
            response_safe: "I will confirm and get back to you.",
            g7_action: "registrar",
            unknown_key: 7,
            gates: { g8: false, g2: true },
        });
    });

    it("inheriting a gate removes its key, but touches nothing else", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("G8 · Did the customer end the conversation?");
        const user = userEvent.setup();

        await user.selectOptions(screen.getByLabelText("G8 · Did the customer end the conversation?"), "inherit");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        expect(JSON.parse(patchBody(server).jev_json as string)).toEqual({
            farewell: "Goodbye!",
            situacoes_de_handoff: ["customer asks for a second copy"],
        });
    });

    it("turning the Jev off on the agent sends active: false and preserves the rest", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Model");
        const user = userEvent.setup();

        await user.click(screen.getByRole("switch", { name: /Turn off Jev on this agent/ }));
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(1));
        expect(JSON.parse(patchBody(server).jev_json as string)).toEqual({
            farewell: "Goodbye!",
            situacoes_de_handoff: ["customer asks for a second copy"],
            gates: { g8: false },
            active: false,
        });
    });

    it("range validation refuses the 9000 ms window without calling the API", async () => {
        const server = serverWith();
        build();
        await screen.findByLabelText("Grouping window (ms)");
        const user = userEvent.setup();

        await user.clear(screen.getByLabelText("Grouping window (ms)"));
        await user.type(screen.getByLabelText("Grouping window (ms)"), "9000");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        expect(await screen.findByText(/use a number from 0 to 8000 ms/)).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(0);
    });

    it("a temperature already set does not go back to empty from the screen: warns, without calling the API", async () => {
        const server = serverWith({ agent: agentJson({ temperature: 0.7 }) });
        build();
        const temperature = await screen.findByLabelText("Temperature");
        expect(temperature).toHaveValue("0.7");
        const user = userEvent.setup();

        await user.clear(temperature);
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        expect(await screen.findByText(/the screen cannot revert to the server default/)).toBeInTheDocument();
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(0);
    });

    it("412 re-reads, adopts the current version and keeps what was typed; the next save uses the new version", async () => {
        const server = serverWith({
            patches: [
                { status: 412, body: { code: "version_conflict", message: "outdated version", details: { current_version: 2, expected_version: 1 } } },
                { status: 200, body: agentJson({ version: 3, model: "gemini-3.8-flash-high" }) },
            ],
            relido: agentJson({ version: 2, model: "another-model" }),
        });
        build();
        await screen.findByLabelText("Model");
        const user = userEvent.setup();

        await user.clear(screen.getByLabelText("Model"));
        await user.type(screen.getByLabelText("Model"), "gemini-3.8-flash-high");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        expect(await screen.findByText(/Someone else saved this agent before you/)).toBeInTheDocument();
        expect(screen.getByLabelText("Model")).toHaveValue("gemini-3.8-flash-high");

        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));
        await waitFor(() => expect(server.callsFor("PATCH", `/agents/${AGENT}`)).toHaveLength(2));
        expect(server.callsFor("PATCH", `/agents/${AGENT}`)[1]!.headers["if-match"]).toBe("2");
        expect(patchBody(server, 1)).toEqual({ model: "gemini-3.8-flash-high" });
    });

    it("an API field error appears on the field, with the API message", async () => {
        serverWith({
            patches: [
                {
                    status: 400,
                    body: {
                        code: "validation_error",
                        message: "invalid data",
                        details: { field: "max_tool_calls", reason: "use at least 1 call" },
                    },
                },
            ],
        });
        build();
        await screen.findByLabelText("Tool calls per message");
        const user = userEvent.setup();

        await user.clear(screen.getByLabelText("Tool calls per message"));
        await user.type(screen.getByLabelText("Tool calls per message"), "1");
        await user.click(screen.getByRole("button", { name: "Save model and Jev" }));

        expect(await screen.findByText("use at least 1 call")).toBeInTheDocument();
    });

    it("a load error shows the error state with a retry", async () => {
        serverWith({ readFailure: true });
        build();
        expect(await screen.findByText("Could not load the agent's model and Jev")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    });

    it("reacts to the locale change with the screen open and keeps the form translated", async () => {
        serverWith();
        build();
        expect(await screen.findByLabelText("Provider")).toBeInTheDocument();

        act(() => {
            setLocale("en-US");
        });

        expect(await screen.findByLabelText("Provider")).toHaveValue("antigravity2api");
        expect(screen.getByLabelText("Model")).toHaveValue("gemini-3.8-flash-tiered");
        expect(screen.getByLabelText("Temperature")).toHaveAttribute("placeholder", "inherits server default");
        expect(screen.getByRole("region", { name: "Language model" })).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Jev: decision gates" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save model and Jev" })).toBeDisabled();
        setLocale("en-US");
    });
});
