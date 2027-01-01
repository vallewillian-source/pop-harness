import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../api/agents";
import type { HomeOperation as OperationData } from "../api/homeOperation";
import type { HomeData } from "../components/shell/homeData";

const store = vi.hoisted(() => ({ data: null as HomeData | null }));
const loader = vi.hoisted(() => ({ load: vi.fn() }));
const reloadSpy = vi.hoisted(() => ({ reload: vi.fn() }));

vi.mock("../components/shell/homeData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../components/shell/homeData")>();
    return {
        ...actual,
        useHomeData: () => ({
            data: store.data,
            loading: false,
            error: null,
            updatedAt: null,
            reload: reloadSpy.reload,
        }),
    };
});

vi.mock("../api/homeOperation", () => ({
    loadHomeOperation: loader.load,
}));

vi.mock("../hooks/usePeople", () => ({
    usePeople: () => ({ people: [], loading: false, error: null, refresh: vi.fn() }),
}));

import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { Home } from "./Home";

const ORG = "org_1";
const NOW = 1_700_000_000_000;
const SESSION_KEY = "poph-console.sessao";

function modelJson(configured: boolean) {
    const url = configured ? "https://openrouter.ai/api/v1" : "";
    const name = configured ? "deepseek/deepseek-v4.1-flash" : "";
    return {
        effective: {
            url_base: url,
            model: name,
            has_key: configured,
            url_base_source: configured ? "saved" : "default",
            model_source: configured ? "saved" : "default",
            key_source: configured ? "saved" : "default",
            url_base_read_only: false,
            model_read_only: false,
            key_read_only: false,
        },
        saved: { url_base: url, model: name, has_key: configured },
        reload: configured
            ? { state: "applied", generation: 4, reason: null }
            : { state: "idle", generation: 0, reason: null },
    };
}

function agent(): Agent {
    return {
        id: "ag_1",
        org_id: ORG,
        name: "Bia",
        slug: "bia",
        description: "",
        status: "active",
        provider: "antigravity",
        model: "model-1",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: NOW,
        updated_at: NOW,
    };
}

function homeData(withAgent: boolean): HomeData {
    return {
        org: {
            id: ORG,
            name: "Example",
            slug: "example",
            status: "active",
            config: {},
            version: 1,
            created_at: NOW,
            updated_at: NOW,
        },
        agents: withAgent ? [agent()] : [],
        groups: [],
        products: [],
        integrations: [],
        tests: {},
        instructions: {},
        conversations: [],
        departments: [],
        capabilities: {
            llm: { configured: withAgent, default_model: "m" },
            search: { ready: true },
            handoff: { native_tool: true },
            contacts: { available: true },
            active_contact: { available: true },
        },
        latestRealTurnState: null,
    };
}

function operation(): OperationData {
    return {
        queue: { count: 0, oldest_waiting_at: null, department_id: null, department_name: null },
        ai: { count: 0, by_agent: [] },
        team: { count: 0, mine: 0 },
        channels: { connected: 0, total: 0, online: false, items: [] },
        generated_at: NOW,
    };
}

function prepareSession(token = "pophg_test", scope: "global" | "org" = "global") {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({ token, scope, orgs: [{ id: ORG, name: "Example" }], kind: "token", role: null, level: "admin", user: null }),
    );
}

function renderHome() {
    return render(
        <SessionProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/inicio`]}>
                <Routes>
                    <Route path="/orgs/:orgId" element={<Home />} />
                    <Route path="/orgs/:orgId/inicio" element={<Home />} />
                    <Route path="/orgs/:orgId/agents/new" element={<div>New assistant wizard</div>} />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents page</div>} />
                    <Route
                        path="/orgs/:orgId/agents/:agentId/test-chat"
                        element={<div>Test chat destination</div>}
                    />
                </Routes>
            </MemoryRouter>
        </SessionProvider>,
    );
}

async function fillModel(user: ReturnType<typeof userEvent.setup>) {
    await user.type(document.getElementById("poph-setup-address")!, "https://openrouter.ai/api/v1");
    await user.type(document.getElementById("poph-setup-model")!, "deepseek/deepseek-v4.1-flash");
    await user.type(document.getElementById("poph-setup-key")!, "sk-secret");
}

beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
    loader.load.mockReset();
    loader.load.mockResolvedValue(operation());
    reloadSpy.reload.mockReset();
    store.data = homeData(false);
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Home first-run setup", () => {
    it("shows Connect a model to a global identity, then the two choices after apply and keeps Start from scratch working", async () => {
        const user = userEvent.setup();
        prepareSession();
        let configured = false;
        new FakeServer()
            .respond("GET", "/admin/v1/instance/model", () => ({
                status: 200,
                body: modelJson(configured),
            }))
            .respond("PUT", "/admin/v1/instance/model", () => ({
                status: 200,
                body: { ...modelJson(false), reload: { state: "applying", generation: 4, reason: null } },
            }))
            .install();
        renderHome();

        expect(await screen.findByRole("heading", { name: "Connect a model" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Try the example company" })).toBeNull();
        await fillModel(user);
        configured = true;
        await user.click(screen.getByRole("button", { name: "Save" }));

        expect(
            await screen.findByRole("heading", { name: "How do you want to start?" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
        expect(reloadSpy.reload).toHaveBeenCalled();
        expect(screen.getByRole("button", { name: "Try the example company" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Start from scratch" }));
        expect(await screen.findByText("New assistant wizard")).toBeInTheDocument();
    });

    it("shows the choices when the model is already configured and the org has no assistant", async () => {
        const user = userEvent.setup();
        prepareSession();
        new FakeServer()
            .respond("GET", "/admin/v1/instance/model", { status: 200, body: modelJson(true) })
            .respond("POST", "/admin/v1/orgs/example", {
                status: 201,
                body: {
                    org: { id: "org_example", name: "Aurora Bikes Store", slug: "aurora-bikes" },
                    created: true,
                    suggested_questions: ["Q1", "Q2", "Q3"],
                    index: {},
                    notice: null,
                },
            })
            .respond("GET", "/admin/v1/orgs/org_example/agents", {
                status: 200,
                body: { items: [{ id: "ag_ava", name: "Ava", status: "active" }], next_cursor: null },
            })
            .install();
        renderHome();

        await user.click(await screen.findByRole("button", { name: "Try the example company" }));
        expect(await screen.findByText("Test chat destination")).toBeInTheDocument();
    });

    it("does not show the choices when the org already has an assistant", async () => {
        prepareSession();
        store.data = homeData(true);
        new FakeServer()
            .respond("GET", "/admin/v1/instance/model", { status: 200, body: modelJson(true) })
            .install();
        renderHome();

        expect(await screen.findByRole("heading", { name: "Bia" })).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
        expect(screen.queryByRole("heading", { name: "How do you want to start?" })).toBeNull();
    });

    it("an organization-scope identity never calls the instance model and sees no setup", async () => {
        prepareSession("poph_org_test", "org");
        store.data = homeData(false);
        const server = new FakeServer().install();
        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeInTheDocument();
        expect(server.calls).toHaveLength(0);
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
        expect(screen.queryByRole("heading", { name: "How do you want to start?" })).toBeNull();
    });

    it("falls back to the current Home when the instance model answers 403", async () => {
        prepareSession();
        new FakeServer()
            .respond("GET", "/admin/v1/instance/model", {
                status: 403,
                body: { code: "forbidden", message: "no platform identity", details: null },
            })
            .install();
        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
    });

    it("falls back to the current Home in managed_mode_required", async () => {
        prepareSession();
        new FakeServer()
            .respond("GET", "/admin/v1/instance/model", {
                status: 409,
                body: { code: "managed_mode_required", message: "not managed", details: null },
            })
            .install();
        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
    });

    it("falls back to the current Home on a network failure", async () => {
        prepareSession();
        new FakeServer().install();
        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
    });
});
