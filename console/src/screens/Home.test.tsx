import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../api/agents";
import type { HomeOperation as OperationData } from "../api/homeOperation";
import type { HomeData } from "../components/shell/homeData";

const store = vi.hoisted(() => ({
    data: null as HomeData | null,
}));

const loader = vi.hoisted(() => ({ load: vi.fn() }));

vi.mock("../components/shell/homeData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../components/shell/homeData")>();
    return {
        ...actual,
        useHomeData: () => ({
            data: store.data,
            loading: false,
            error: null,
            updatedAt: null,
            reload: () => undefined,
        }),
    };
});

vi.mock("../api/homeOperation", () => ({
    loadHomeOperation: loader.load,
}));

import { SessionProvider } from "../session/Session";
import { Home } from "./Home";

const ORG = "org_1";
const NOW = 1_700_000_000_000;
const SESSION_KEY = "poph-console.sessao";

function prepareTokenSession(): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "pophg_test",
            scope: "global",
            orgs: [{ id: ORG, name: "Example" }],
            kind: "token",
            role: null,
            level: "admin",
            user: null,
        }),
    );
}

function agent(overrides: Partial<Agent> = {}): Agent {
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
        ...overrides,
    };
}

function dataWith(count: number): HomeData {
    const agents = count === 0 ? [] : [agent()];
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
        agents,
        groups: [],
        products: [],
        integrations:
            count === 0
                ? {}
                : {
                      ag_1: [
                          {
                              id: "int_1",
                              kind: "whatsapp",
                              status: "active",
                              connection_state: "connected",
                              version: 1,
                              has_secret: true,
                              configuration: null,
                          },
                      ],
                  },
        tests:
            count === 0
                ? {}
                : {
                      ag_1: [
                          {
                              id: "tc_1",
                              org_id: ORG,
                              agent_id: "ag_1",
                              channel: "web",
                              status: "open",
                              summary: null,
                              version: 1,
                              message_count: 1,
                              created_at: NOW,
                              updated_at: NOW,
                              last_message_at: NOW,
                          },
                      ],
                  },
        instructions: {},
    };
}

function operation(): OperationData {
    return {
        queue: {
            count: 3,
            oldest_waiting_at: NOW - 18 * 60_000,
            department_id: "dep_1",
            department_name: "Reception",
        },
        ai: { count: 7, by_agent: [{ agent_id: "ag_1", name: "Bia", count: 7 }] },
        team: { count: 2, mine: 1 },
        channels: {
            connected: 1,
            total: 1,
            online: true,
            items: [{ channel: "whatsapp", connected: true, online: true }],
        },
        generated_at: NOW,
    };
}

function renderHome() {
    return render(
        <SessionProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}`]}>
                <Routes>
                    <Route path="/orgs/:orgId" element={<Home />} />
                </Routes>
            </MemoryRouter>
        </SessionProvider>,
    );
}

describe("Home live stages", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareTokenSession();
        loader.load.mockReset();
        loader.load.mockResolvedValue(operation());
        store.data = dataWith(1);
    });

    it("shows the green hero and Operação agora, and dismisses the hero for good", async () => {
        const user = userEvent.setup();
        const first = renderHome();

        expect(await screen.findByText("Your support is live")).toBeVisible();
        expect(screen.getByRole("button", { name: "Close for good" })).toBeVisible();
        expect(await screen.findByText("Running now")).toBeVisible();
        expect(screen.queryByText("Next steps")).toBeNull();

        await user.click(screen.getByRole("button", { name: "Close for good" }));

        await waitFor(() => expect(screen.queryByText("Your support is live")).toBeNull());
        expect(screen.getByText("Running now")).toBeVisible();
        expect(
            window.localStorage.getItem("poph-console.hero-dismissed.token.org_1"),
        ).toBe("true");

        first.unmount();
        renderHome();

        expect(await screen.findByText("Running now")).toBeVisible();
        expect(screen.queryByText("Your support is live")).toBeNull();
    });

    it("brings the amber hero back when the org has no agent, ignoring the stored value", async () => {
        window.localStorage.setItem("poph-console.hero-dismissed.token.org_1", "true");
        store.data = dataWith(0);

        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeVisible();
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(screen.getByText("Next steps")).toBeVisible();
        expect(screen.queryByText("Running now")).toBeNull();
    });
});
