import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
import { setLocale } from "../i18n";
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
        conversations: [],
        departments: [],
    };
}

function deployingData(): HomeData {
    return {
        ...dataWith(1),
        integrations: { ag_1: [] },
        tests: { ag_1: [] },
    };
}

function connectedChannel(): HomeData["integrations"] {
    return {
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
    };
}

function channelFor(agentId: string, state = "connected") {
    return {
        id: `int_${agentId}`,
        kind: "whatsapp",
        status: "active",
        connection_state: state,
        version: 1,
        has_secret: true,
        configuration: null,
    };
}

function testFor(agentId: string) {
    return {
        id: `tc_${agentId}`,
        org_id: ORG,
        agent_id: agentId,
        channel: "web",
        status: "open",
        summary: null,
        version: 1,
        message_count: 1,
        created_at: NOW,
        updated_at: NOW,
        last_message_at: NOW,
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
                    <Route path="/orgs/:orgId/channels" element={<div>Channels page</div>} />
                    <Route
                        path="/orgs/:orgId/inbox/:conversationId"
                        element={<div>Inbox conversation page</div>}
                    />
                    <Route
                        path="/orgs/:orgId/agents/:agentId/test-chat"
                        element={<div>Test chat page</div>}
                    />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents page</div>} />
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
        expect(screen.queryByText("Today")).toBeNull();
        expect(screen.queryByText("Recent")).toBeNull();
        expect(screen.getByText("Glossary and shortcuts")).toBeVisible();
        expect(await screen.findByText(/conversations right now/)).toBeVisible();
        expect(screen.getByText(/^Last test /)).toBeVisible();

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

describe("Home page date", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareTokenSession();
        loader.load.mockReset();
        loader.load.mockResolvedValue(operation());
        store.data = dataWith(1);
    });

    afterEach(() => setLocale("en-US"));

    it("renders the date as a chip with a capitalized weekday in English", async () => {
        const view = renderHome();

        const chip = await waitFor(() => {
            const node = view.container.querySelector(".poph-hm__date");
            expect(node).not.toBeNull();
            return node as HTMLElement;
        });
        const weekday = chip.querySelector(".poph-hm__date-weekday")?.textContent ?? "";
        const day = chip.querySelector(".poph-hm__date-day")?.textContent ?? "";

        expect(chip.querySelector("svg")).not.toBeNull();
        expect(weekday).toMatch(/^[A-Z][a-z]+$/);
        expect(day).toMatch(/^[A-Z][a-z]+ \d{1,2}$/);
        expect(screen.queryByText("Today")).toBeNull();
        expect(screen.queryByText("Recent")).toBeNull();
    });

    it("renders the date chip without -feira and without the activity label in Portuguese", async () => {
        setLocale("pt-BR");
        const view = renderHome();

        const chip = await waitFor(() => {
            const node = view.container.querySelector(".poph-hm__date");
            expect(node).not.toBeNull();
            return node as HTMLElement;
        });
        const weekday = chip.querySelector(".poph-hm__date-weekday")?.textContent ?? "";
        const day = chip.querySelector(".poph-hm__date-day")?.textContent ?? "";

        expect(chip.querySelector("svg")).not.toBeNull();
        expect(weekday).toMatch(/^[A-Z]/);
        expect(weekday).not.toContain("-feira");
        expect(day).toMatch(/^\d{1,2} de [a-zà-ú]+$/);
        expect(screen.queryByText("Hoje")).toBeNull();
        expect(screen.queryByText("Recente")).toBeNull();
    });
});

describe("Home setup stages", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareTokenSession();
        loader.load.mockReset();
        loader.load.mockResolvedValue(operation());
    });

    it("empty stage shows the amber hero, 5 steps and the nude assistant empty state", async () => {
        store.data = dataWith(0);

        renderHome();

        expect(await screen.findByText("Let's get your support live")).toBeVisible();
        expect(screen.getByText("Start with your company and your first assistant.")).toBeVisible();
        expect(screen.getByText("Not set up")).toBeVisible();
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(screen.getByText("0 of 5 completed")).toBeVisible();
        expect(screen.getByText("No assistants yet")).toBeVisible();
        expect(screen.getByRole("button", { name: /Create first assistant/ })).toBeVisible();
        expect(screen.queryByText("Create the first one to start answering")).toBeNull();
        expect(screen.queryByText("Clinic")).toBeNull();
        expect(screen.getByText("Nothing here yet")).toBeVisible();
        expect(screen.getByText("Conversation tests, knowledge base changes and channel events show up here.")).toBeVisible();
        expect(screen.queryByText("Today")).toBeNull();
        expect(screen.queryByText("Recent")).toBeNull();
        expect(screen.getAllByText("Connect WhatsApp")).toHaveLength(1);
    });

    it("empty stage points the CTA at the assistants when the company already exists", async () => {
        const user = userEvent.setup();
        store.data = dataWith(0);

        renderHome();

        await user.click(await screen.findByRole("button", { name: "Start setup" }));
        expect(await screen.findByText("Agents page")).toBeVisible();
    });

    it("deploy stage shows 4 steps and points the hero CTA at the pending channel", async () => {
        const user = userEvent.setup();
        store.data = deployingData();

        renderHome();

        expect(await screen.findByText("2 steps left")).toBeVisible();
        expect(screen.getByText("Next up: Channel.")).toBeVisible();
        expect(screen.getByText("Needs setup")).toBeVisible();
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(screen.getByText("2 of 4 completed")).toBeVisible();
        expect(screen.getByText("No channel")).toBeVisible();
        expect(screen.getByRole("link", { name: /Connect a channel/ })).toBeVisible();
        expect(screen.queryByText("Recent")).toBeNull();
        expect(screen.getByRole("link", { name: "Bia" })).toBeVisible();
        expect(screen.getByText("Add assistant")).toBeVisible();
        expect(screen.getByRole("button", { name: /Create assistant/ })).toBeVisible();

        await user.click(screen.getByRole("button", { name: "Connect WhatsApp" }));
        expect(await screen.findByText("Channels page")).toBeVisible();
    });

    it("deploy stage points the hero CTA at the test when only the test is pending", async () => {
        const user = userEvent.setup();
        store.data = { ...deployingData(), integrations: connectedChannel() };

        renderHome();

        expect(await screen.findByText("Missing 1 step")).toBeVisible();
        expect(screen.getByText("Next up: Test.")).toBeVisible();
        expect(screen.getByText("3 of 4 completed")).toBeVisible();
        expect(screen.getByText("Connect WhatsApp")).toBeVisible();
        expect(screen.queryByText("Recent")).toBeNull();

        await user.click(screen.getByRole("button", { name: "Test now" }));
        expect(await screen.findByText("Test chat page")).toBeVisible();
    });

    it("shows the assistant meta skeleton while the operation snapshot loads", async () => {
        loader.load.mockReturnValue(new Promise(() => undefined));
        store.data = dataWith(1);

        const view = renderHome();

        expect(await screen.findByRole("heading", { name: "Bia" })).toBeVisible();
        await waitFor(() =>
            expect(
                view.container.querySelector(
                    '.poph-hm-agent__meta [class*="sofa-skeleton"]',
                ),
            ).not.toBeNull(),
        );
        expect(screen.queryByText(/active conversations/)).toBeNull();
    });

    it("uses the latest test updated_at when the conversation has no message", async () => {
        const data = dataWith(1);
        data.tests = {
            ag_1: [
                {
                    ...data.tests["ag_1"]![0]!,
                    last_message_at: null,
                    updated_at: NOW,
                },
            ],
        };
        store.data = data;

        renderHome();

        expect(await screen.findByText(/conversations right now/)).toBeVisible();
        expect(screen.getByText(/^Last test /)).toBeVisible();
    });

    it("renders no live count when the operation snapshot fails", async () => {
        const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
        loader.load.mockRejectedValue(new Error("offline"));
        store.data = dataWith(1);

        renderHome();

        expect(screen.queryByText(/conversations right now/)).toBeNull();
        expect(screen.getByText(/^Last test /)).toBeVisible();
        await waitFor(() => expect(logged).toHaveBeenCalled());
        logged.mockRestore();
    });

    it("opens the transferred conversation from the activity row", async () => {
        const user = userEvent.setup();
        store.data = {
            ...dataWith(1),
            conversations: [
                {
                    id: "conv_1",
                    org_id: ORG,
                    agent_id: "ag_1",
                    channel: "whatsapp",
                    status: "transferred",
                    external_peer: "5511999998888",
                    client_name: "Ana Paula",
                    agent_name: "Bia",
                    summary: null,
                    target_department_id: "dep_1",
                    assignee_id: null,
                    version: 1,
                    created_at: NOW,
                    updated_at: NOW,
                    last_message_at: NOW,
                    transferred_at: NOW + 100,
                },
            ],
            departments: [
                {
                    id: "dep_1",
                    org_id: ORG,
                    name: "Reception",
                    description: "",
                    status: "active",
                    version: 1,
                    created_at: NOW,
                    updated_at: NOW,
                },
            ],
        };

        renderHome();

        await user.click(
            await screen.findByRole("button", { name: /^Forwarded to Reception/ }),
        );
        expect(await screen.findByText("Inbox conversation page")).toBeVisible();
    });

    it("shows a card that needs a fix before a healthy one", async () => {
        const data = dataWith(1);
        data.agents = [
            agent({ id: "ag_1", name: "Bia" }),
            agent({ id: "ag_2", name: "Léo" }),
        ];
        data.integrations = {
            ag_1: [channelFor("ag_1", "disconnected")],
            ag_2: [channelFor("ag_2")],
        };
        data.tests = { ag_1: [testFor("ag_1")], ag_2: [testFor("ag_2")] };
        store.data = data;

        const view = renderHome();

        await waitFor(() =>
            expect(
                Array.from(view.container.querySelectorAll(".poph-hm-agent__name")).map(
                    (node) => node.textContent,
                ),
            ).toEqual(["Bia", "Léo"]),
        );
    });

    it("caps the assistant cards at two and opens the activity resource", async () => {
        const user = userEvent.setup();
        const data = dataWith(1);
        data.agents = [
            agent({ id: "ag_1", name: "Bia" }),
            agent({ id: "ag_2", name: "Léo" }),
            agent({ id: "ag_3", name: "Ana" }),
        ];
        data.integrations = {
            ag_1: [channelFor("ag_1")],
            ag_2: [channelFor("ag_2")],
            ag_3: [channelFor("ag_3")],
        };
        data.tests = {
            ag_1: [testFor("ag_1")],
            ag_2: [testFor("ag_2")],
            ag_3: [testFor("ag_3")],
        };
        store.data = data;

        renderHome();

        expect(await screen.findByRole("heading", { name: "Bia" })).toBeVisible();
        expect(screen.getByRole("heading", { name: "Léo" })).toBeVisible();
        expect(screen.queryByRole("heading", { name: "Ana" })).toBeNull();

        await user.click(screen.getAllByRole("button", { name: /^Test on / })[0]!);
        expect(await screen.findByText("Test chat page")).toBeVisible();
    });
});
