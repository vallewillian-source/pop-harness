import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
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

const peopleStore = vi.hoisted(() => ({
    people: [] as { actorId: string; name: string }[],
}));

vi.mock("../hooks/usePeople", () => ({
    usePeople: () => ({
        people: peopleStore.people,
        loading: false,
        error: null,
        refresh: vi.fn(),
    }),
}));

import { SessionProvider } from "../session/Session";
import { setLocale } from "../i18n";
import { Home } from "./Home";

const ORG = "org_1";
const NOW = 1_700_000_000_000;
const SESSION_KEY = "poph-console.sessao";

function prepareTokenSession(level = "admin"): void {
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

const group = {
    id: "grp_1",
    org_id: ORG,
    name: "Policies and hours",
    description: "",
    status: "active",
    version: 1,
    created_at: NOW,
    updated_at: NOW,
};

const capabilities = {
    llm: { configured: true, default_model: "model-1" },
    search: { ready: true },
    handoff: { native_tool: true },
    contacts: { available: true },    active_contact: { available: true },
};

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
        groups: count === 0 ? [] : [group],
        products: [],
        integrations:
            count === 0
                ? []
                : [
                      {
                          id: "int_1",
                          agent_id: "ag_1",
                          kind: "whatsapp",
                          status: "active",
                          connection_state: "connected",
                          version: 1,
                          has_secret: true,
                          configuration: null,
                      },
                  ],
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
                              answered_turns: 1,
                              last_turn_state: "done",
                              created_at: NOW,
                              updated_at: NOW,
                              last_message_at: NOW,
                          },
                      ],
                  },
        instructions: {},
        conversations: [],
        departments: [],
        capabilities,
        latestRealTurnState: null,
    };
}

function deployingData(): HomeData {
    return {
        ...dataWith(1),
        groups: [],
        integrations: [],
        tests: { ag_1: [] },
    };
}

function connectedChannel(): HomeData["integrations"] {
    return [
        {
            id: "int_1",
            agent_id: "ag_1",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: null,
        },
    ];
}

function assistantLessChannel() {
    return {
        id: "int_less",
        agent_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5521973900086", department_id: "dep_1" },
    };
}

function memberChannel(): HomeData["integrations"][number] {
    return {
        id: "int_member",
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: "user:alice",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5521973900086" },
    };
}

function channelFor(agentId: string, state = "connected") {
    return {
        id: `int_${agentId}`,
        agent_id: agentId,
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
        answered_turns: 1,
        last_turn_state: "done",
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
                    <Route path="/orgs/:orgId/agents/new" element={<div>New assistant wizard</div>} />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents page</div>} />
                    <Route path="/orgs/:orgId/knowledge" element={<div>Knowledge page</div>} />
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

    it("shows the green hero and the running-now panel, and dismisses the hero for good", async () => {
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
        expect(screen.getByText("1 of 5 completed")).toBeVisible();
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

    it("empty stage points the CTA at the new assistant wizard for write users", async () => {
        const user = userEvent.setup();
        store.data = dataWith(0);

        renderHome();

        expect(
            await screen.findByRole("link", { name: /Create first assistant/ }),
        ).toHaveAttribute("href", `/orgs/${ORG}/agents/new`);
        await user.click(await screen.findByRole("button", { name: "Start setup" }));
        expect(await screen.findByText("New assistant wizard")).toBeVisible();
    });

    it("empty stage points the CTA at the assistants list for read-only users", async () => {
        const user = userEvent.setup();
        prepareTokenSession("read");
        store.data = dataWith(0);

        renderHome();

        expect(
            await screen.findByRole("link", { name: /Create first assistant/ }),
        ).toHaveAttribute("href", `/orgs/${ORG}/agents`);
        await user.click(await screen.findByRole("button", { name: "Start setup" }));
        expect(await screen.findByText("Agents page")).toBeVisible();
    });

    it("deploy stage shows 5 steps and points the hero CTA at the pending knowledge", async () => {
        const user = userEvent.setup();
        store.data = deployingData();

        renderHome();

        expect(await screen.findByText("3 steps left")).toBeVisible();
        expect(screen.getByText("Next up: Knowledge.")).toBeVisible();
        expect(screen.getByText("Needs setup")).toBeVisible();
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(screen.getByText("2 of 5 completed")).toBeVisible();
        expect(screen.getByText("No channel")).toBeVisible();
        expect(screen.queryByText("Recent")).toBeNull();
        expect(screen.getByRole("link", { name: "Bia" })).toBeVisible();
        expect(screen.getByText("Add assistant")).toBeVisible();
        expect(screen.getByRole("button", { name: /Create assistant/ })).toBeVisible();

        await user.click(screen.getByRole("button", { name: "Add knowledge" }));
        expect(await screen.findByText("Knowledge page")).toBeVisible();
    });

    it("deploy stage points the hero CTA at the test when only the test is pending", async () => {
        const user = userEvent.setup();
        store.data = { ...deployingData(), groups: [group], integrations: connectedChannel() };

        renderHome();

        expect(await screen.findByText("Missing 1 step")).toBeVisible();
        expect(screen.getByText("Next up: Test.")).toBeVisible();
        expect(screen.getByText("4 of 5 completed")).toBeVisible();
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

    it("shows the create assistant card with exactly one assistant in the live stage", async () => {
        store.data = dataWith(1);

        renderHome();

        expect(await screen.findByRole("heading", { name: "Bia" })).toBeVisible();
        expect(screen.getByText("Add assistant")).toBeVisible();
        expect(screen.getByRole("button", { name: /Create assistant/ })).toBeVisible();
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
            agent({ id: "ag_2", name: "Leo" }),
        ];
        data.integrations = [
            channelFor("ag_1", "disconnected"),
            channelFor("ag_2"),
        ];
        data.tests = { ag_1: [testFor("ag_1")], ag_2: [testFor("ag_2")] };
        store.data = data;

        const view = renderHome();

        await waitFor(() =>
            expect(
                Array.from(view.container.querySelectorAll(".poph-hm-agent__name")).map(
                    (node) => node.textContent,
                ),
            ).toEqual(["Bia", "Leo"]),
        );
    });

    it("caps the assistant cards at two and opens the activity resource", async () => {
        const user = userEvent.setup();
        const data = dataWith(1);
        data.agents = [
            agent({ id: "ag_1", name: "Bia" }),
            agent({ id: "ag_2", name: "Leo" }),
            agent({ id: "ag_3", name: "Ana" }),
        ];
        data.integrations = [
            channelFor("ag_1"),
            channelFor("ag_2"),
            channelFor("ag_3"),
        ];
        data.tests = {
            ag_1: [testFor("ag_1")],
            ag_2: [testFor("ag_2")],
            ag_3: [testFor("ag_3")],
        };
        store.data = data;

        renderHome();

        expect(await screen.findByRole("heading", { name: "Bia" })).toBeVisible();
        expect(screen.getByRole("heading", { name: "Leo" })).toBeVisible();
        expect(screen.queryByRole("heading", { name: "Ana" })).toBeNull();
        expect(screen.queryByText("Add assistant")).toBeNull();

        await user.click(screen.getAllByRole("button", { name: /^Test on / })[0]!);
        expect(await screen.findByText("Test chat page")).toBeVisible();
    });

    it("counts an assistant-less channel as connected in the next steps", async () => {
        store.data = {
            ...deployingData(),
            integrations: [assistantLessChannel()],
        };

        renderHome();

        expect(await screen.findByText("2 steps left")).toBeVisible();
        expect(screen.getByText("Next up: Knowledge.")).toBeVisible();
        expect(screen.getByText("3 of 5 completed")).toBeVisible();
        const steps = document.querySelector(".poph-hm-steps");
        expect(steps).not.toBeNull();
        expect(
            within(steps as HTMLElement).getByText("WhatsApp connected"),
        ).toBeInTheDocument();
    });

    it("shows the assistant-less channel as connected with no-assistant activity and no broken avatar", async () => {
        const data = dataWith(1);
        data.integrations = [assistantLessChannel()];
        store.data = data;

        renderHome();

        expect(await screen.findByText("Your support is live")).toBeVisible();
        expect(
            screen.getByText(/AI connected · WhatsApp connected · 1 assistant in operation/),
        ).toBeVisible();
        const panel = document.querySelector(".poph-hm-activity");
        expect(panel).not.toBeNull();
        expect(
            within(panel as HTMLElement).getByText("WhatsApp connected"),
        ).toBeInTheDocument();
        expect(
            within(panel as HTMLElement).getByText(
                "+55 (21) 97390-0086 · No assistant",
            ),
        ).toBeInTheDocument();
        expect(panel?.querySelector("img")).toBeNull();
    });

    it("counts a member-owned channel as connected and shows the member name and avatar in activity", async () => {
        peopleStore.people = [{ actorId: "user:alice", name: "Alice Souza" }];
        const data = dataWith(1);
        data.integrations = [memberChannel()];
        store.data = data;

        renderHome();

        expect(await screen.findByText("Your support is live")).toBeVisible();
        expect(
            screen.getByText(/AI connected · WhatsApp connected · 1 assistant in operation/),
        ).toBeVisible();
        const panel = document.querySelector(".poph-hm-activity");
        expect(panel).not.toBeNull();
        expect(
            within(panel as HTMLElement).getByText("WhatsApp connected"),
        ).toBeInTheDocument();
        expect(
            within(panel as HTMLElement).getByText(
                "+55 (21) 97390-0086 · Alice Souza",
            ),
        ).toBeInTheDocument();
        const avatar = panel?.querySelector(".poph-hm-activity__icon .sofa-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar?.getAttribute("style") ?? "").toContain("--pop-identity-members");
    });

    it("falls back to the actor id name when the member is not in the people list", async () => {
        peopleStore.people = [];
        const data = dataWith(1);
        data.integrations = [memberChannel()];
        store.data = data;

        renderHome();

        expect(await screen.findByText("Your support is live")).toBeVisible();
        expect(screen.getByText("+55 (21) 97390-0086 · alice")).toBeInTheDocument();
    });
});

afterEach(() => {
    peopleStore.people = [];
});

describe("Home proof of life", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareTokenSession();
        loader.load.mockReset();
        loader.load.mockResolvedValue(operation());
    });

    it("keeps the hero in attention while the test has messages but no answered turn", async () => {
        const data = dataWith(1);
        data.tests = {
            ag_1: [
                {
                    ...data.tests["ag_1"]![0]!,
                    answered_turns: 0,
                    last_turn_state: null,
                },
            ],
        };
        store.data = data;

        renderHome();

        expect(await screen.findByText("Missing 1 step")).toBeVisible();
        expect(screen.getByText("Next up: Test.")).toBeVisible();
        expect(screen.getByText("4 of 5 completed")).toBeVisible();
        expect(screen.queryByText("Your support is live")).toBeNull();
        expect(screen.queryByText("Running now")).toBeNull();
        expect(screen.getByText("Next steps")).toBeVisible();
    });

    it("shows attention with the fix step when the latest test turn failed", async () => {
        const user = userEvent.setup();
        const data = dataWith(1);
        data.tests = {
            ag_1: [
                {
                    ...data.tests["ag_1"]![0]!,
                    id: "tc_old",
                    answered_turns: 1,
                    last_turn_state: "done",
                    last_message_at: NOW - 1000,
                    updated_at: NOW - 1000,
                },
                {
                    ...data.tests["ag_1"]![0]!,
                    id: "tc_new",
                    answered_turns: 0,
                    last_turn_state: "failed",
                    last_message_at: NOW,
                    updated_at: NOW,
                },
            ],
        };
        store.data = data;

        renderHome();

        expect(await screen.findByText("Missing 1 step")).toBeVisible();
        expect(
            screen.getByText("The last test failed. Fix the AI and test again."),
        ).toBeVisible();
        expect(screen.getByText("AI with error in the last test")).toBeVisible();
        expect(screen.queryByText("Your support is live")).toBeNull();
        expect(screen.queryByText("Running now")).toBeNull();

        await user.click(screen.getByRole("button", { name: "Fix the AI and test again" }));
        expect(await screen.findByText("Test chat page")).toBeVisible();
    });

    it("reads AI not connected when the capability is off even with an answered test", async () => {
        const data = dataWith(1);
        data.capabilities = {
            ...capabilities,
            llm: { configured: false, default_model: "" },
        };
        store.data = data;

        renderHome();

        expect(await screen.findByText("Your support is live")).toBeVisible();
        expect(screen.getByText(/AI not connected/)).toBeVisible();
        expect(screen.queryByText(/AI connected ·/)).toBeNull();
    });

    it("shows the server operation counters without counting simulator conversations", async () => {
        const base = operation();
        loader.load.mockResolvedValue({
            ...base,
            queue: { ...base.queue, count: 0, department_name: null },
            ai: { count: 0, by_agent: [] },
            team: { count: 0, mine: 0 },
        });
        store.data = dataWith(1);

        const view = renderHome();

        expect(await screen.findByText("Running now")).toBeVisible();
        expect(screen.getByText("With AI assistants")).toBeVisible();
        await waitFor(() => {
            const chip = view.container.querySelector(".poph-hm-operation__chip");
            expect(chip?.textContent).toBe("0");
        });
        expect(screen.queryByText("Bia (7)")).toBeNull();
    });
});
