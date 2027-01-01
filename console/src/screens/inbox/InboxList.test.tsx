import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within, cleanup } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import { InboxList } from "./InboxList";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer, apiError, textStream, type Call } from "../../testing/server";
import type { InstallPromptEvent } from "../../components/pwa/PwaBanners";

const access = vi.hoisted(() => ({ canAdmin: false, canWrite: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_teste",
            scope: "org",
            orgs: [{ id: "org_1", name: "Aurora Clinic", slug: "aurora", status: "active" }],
            kind: "human",
            role: "operator",
            level: "write",
            user: {
                id: "actor_1",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: access.canWrite,
        canAdmin: access.canAdmin,
    }),
}));

const NOW = Date.now();
const TODAY_START = (() => {
    const day = new Date(NOW);
    day.setHours(0, 0, 0, 0);
    return day.getTime();
})();
const ORG = "org_1";

const DEPARTMENTS = {
    items: [
        { id: "dep_1", org_id: ORG, name: "Reception", description: "", status: "active", created_at: 1, updated_at: 1, version: 1 },
        { id: "dep_2", org_id: ORG, name: "Sales", description: "", status: "active", created_at: 1, updated_at: 1, version: 1 },
    ],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown>) {
    return {
        id: "conv_1",
        org_id: ORG,
        agent_id: "agt_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        agent: { id: "agt_1", name: "Bia" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 3_600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: { text: "Hello", at: NOW - 60_000, origin: "client", author_name: null },
        unread: 0,
        ...overrides,
    };
}

const QUEUE_OLD = conversation({
    id: "conv_q1",
    client_name: "Ana Old",
    status: "transferred",
    owner_type: "queue",
    transferred_at: NOW - 10 * 60_000,
    last_message_at: NOW - 10 * 60_000,
    unread: 1,
});

const QUEUE_NEW = conversation({
    id: "conv_q2",
    client_name: "Carlos New",
    status: "transferred",
    owner_type: "queue",
    transferred_at: NOW - 3 * 60_000,
    last_message_at: NOW - 3 * 60_000,
    unread: 3,
});

const ACTIVE_AI = conversation({
    id: "conv_a1",
    client_name: "Juliana AI",
    owner_type: "agent",
    last_message_at: NOW - 60_000,
    last_message: { text: "Can I send the values?", at: NOW - 60_000, origin: "agent", author_name: "Bia" },
    unread: 2,
});

const ACTIVE_HUMAN = conversation({
    id: "conv_h1",
    client_name: "Marina Human",
    assignee_id: "actor_1",
    assignee: { id: "actor_1", name: "Marina Souza" },
    last_message_at: NOW - 5 * 60_000,
    last_message: { text: "I replied", at: NOW - 5 * 60_000, origin: "human", author_name: "Marina Souza" },
});

const CLOSED_TODAY = conversation({
    id: "conv_c1",
    client_name: "Marcos Closed",
    status: "closed",
    closed_by_name: "Marina Souza",
    last_message_at: TODAY_START,
    last_message: { text: "Thanks", at: TODAY_START, origin: "client", author_name: null },
});

const CLOSED_YESTERDAY = conversation({
    id: "conv_c2",
    client_name: "Older Closed",
    status: "closed",
    last_message_at: NOW - 48 * 3_600_000,
    last_message: {
        text: "Old reply",
        at: NOW - 48 * 3_600_000,
        origin: "client",
        author_name: null,
    },
});

const COUNTS = { all: 6, queue: 2, mine: 1, ai: 2, unread: 3 };

const PAGE = {
    items: [ACTIVE_AI, QUEUE_NEW, CLOSED_TODAY, ACTIVE_HUMAN, QUEUE_OLD, CLOSED_YESTERDAY],
    counts: COUNTS,
    next_cursor: null,
};

const CLOSED_PAGE = {
    items: [CLOSED_TODAY, CLOSED_YESTERDAY],
    counts: { all: 6, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
    next_cursor: null,
};

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

function listPage(call: Call) {
    return call.url.includes("status=closed")
        ? { status: 200, body: CLOSED_PAGE }
        : { status: 200, body: PAGE };
}

function installPage(page: unknown = PAGE, events: () => unknown = () => ({ status: 200, stream: openStream() })) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/conversations", (call) => {
            if (page === PAGE) return listPage(call);
            return { status: 200, body: page };
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/admin/v1/orgs/org_1/events", () => events() as never)
        .respond("GET", "/active-contact/targets", { status: 200, body: { sections: [] } })
        .respond("GET", "/admin/v1/orgs/org_1/members", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .install();
}

function build(path = "/orgs/org_1/inbox") {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox" element={<InboxList />} />
                <Route
                    path="/orgs/:orgId/inbox/:conversationId"
                    element={<p>Conversation opened</p>}
                />
                <Route path="/orgs/:orgId/channels" element={<p>Channels opened</p>} />
            </Routes>
        </MemoryRouter>,
    );
}

function LocationProbe() {
    const location = useLocation();
    return <p data-testid="location-search">{location.search}</p>;
}

function buildWithProbe(path = "/orgs/org_1/inbox") {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox" element={<InboxList />} />
                <Route
                    path="/orgs/:orgId/inbox/:conversationId"
                    element={<p>Conversation opened</p>}
                />
            </Routes>
            <LocationProbe />
        </MemoryRouter>,
    );
}

function namesIn(section: HTMLElement): string[] {
    return Array.from(section.querySelectorAll(".poph-conv-item__name")).map(
        (element) => element.textContent ?? "",
    );
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
    Element.prototype.scrollIntoView = vi.fn();
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    clearAvatarCache();
    clearPeopleCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
    access.canAdmin = false;
    access.canWrite = true;
});

describe("Inbox list", () => {
    it("groups the all tab by urgency: waiting oldest first, then yours, then in service newest first", async () => {
        installPage();
        const { container } = build();

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();

        const waiting = screen.getByLabelText("Waiting for an attendant");
        const mine = screen.getByRole("region", { name: "With you" });
        const serving = screen.getByLabelText("In service");

        expect(namesIn(waiting)).toEqual(["Ana Old", "Carlos New"]);
        expect(namesIn(mine)).toEqual(["Marina Human"]);
        expect(namesIn(serving)).toEqual(["Juliana AI"]);
        expect(screen.queryByText("Marcos Closed")).toBeNull();
        expect(
            screen.getByRole("button", { name: /Closed today · 1/ }),
        ).toBeInTheDocument();

        const allTab = screen.getByRole("tab", { name: /^All/ });
        const queueTab = screen.getByRole("tab", { name: /^In queue/ });
        expect(within(allTab).getByText("6")).toBeInTheDocument();
        expect(within(queueTab).getByText("2")).toBeInTheDocument();
        expect(
            container.querySelector(".poph-inbox-tab__count--queue"),
        ).not.toBeNull();
    });

    it("opens the new conversation modal from the header", async () => {
        const user = userEvent.setup();
        installPage();
        build();

        await screen.findByText("Ana Old");
        await user.click(screen.getByRole("button", { name: "New conversation" }));

        const dialog = await screen.findByRole("dialog", { name: "New conversation" });
        expect(within(dialog).getByRole("combobox", { name: "With whom" })).toBeInTheDocument();
    });

    it("hides the new conversation button from a reader", async () => {
        access.canWrite = false;
        installPage();
        build();

        await screen.findByText("Ana Old");
        expect(screen.queryByRole("button", { name: "New conversation" })).toBeNull();
    });

    it("applies the closed filter from the closed-today link", async () => {
        const user = userEvent.setup();
        const server = installPage();
        build();

        await screen.findByText("Ana Old");
        await user.click(screen.getByRole("button", { name: /Closed today/ }));

        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("status=closed")),
            ).toBe(true);
        });

        expect(await screen.findByText("Marcos Closed")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: /Status: Closed/ }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Clear" })).toBeInTheDocument();
    });

    it("keeps the filters in the popover and shows active filters as removable chips", async () => {
        const user = userEvent.setup();
        const server = installPage();
        build();

        await screen.findByText("Ana Old");
        await user.click(screen.getByRole("button", { name: "Filters" }));

        const panel = screen.getByRole("dialog", { name: "Filters" });
        await user.selectOptions(within(panel).getByLabelText("Channel"), "whatsapp");
        await user.click(within(panel).getByRole("button", { name: "Unread" }));

        await waitFor(() => {
            const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/conversations");
            const last = calls[calls.length - 1];
            expect(last?.url).toContain("channel=whatsapp");
            expect(last?.url).toContain("unread=true");
        });

        expect(
            screen.getByRole("button", { name: /Channel: WhatsApp/ }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Remove filter Unread" }),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: /Channel: WhatsApp/ }));

        await waitFor(() => {
            expect(screen.queryByRole("button", { name: /Channel: WhatsApp/ })).toBeNull();
            const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/conversations");
            const last = calls[calls.length - 1];
            expect(last?.url).not.toContain("channel=whatsapp");
        });

        await user.click(screen.getByRole("button", { name: "Clear" }));

        await waitFor(() => {
            expect(screen.queryByRole("button", { name: "Remove filter Unread" })).toBeNull();
        });
    });

    it("shows the live SSE state and the reconnecting state", async () => {
        installPage();
        build();
        expect(await screen.findByText("Live")).toBeInTheDocument();

        cleanup();
        installPage(PAGE, () => apiError(500, "events", "boom"));
        build();
        expect(await screen.findByText("Reconnecting…")).toBeInTheDocument();
    });

    it("takes a queued conversation from the row without opening it", async () => {
        const user = userEvent.setup();
        const server = installPage();
        server.respond("POST", "/admin/v1/orgs/org_1/conversations/conv_q1/takeover", {
            status: 200,
            body: { ...QUEUE_OLD, status: "transferred", assignee_id: "actor_1" },
        });
        server.install();
        build();

        await screen.findByText("Ana Old");
        const buttons = screen.getAllByRole("button", { name: "Take over" });
        await user.click(buttons[0] as HTMLElement);

        await waitFor(() => {
            expect(
                server.callsFor(
                    "POST",
                    "/admin/v1/orgs/org_1/conversations/conv_q1/takeover",
                ),
            ).toHaveLength(1);
        });
        expect(screen.queryByText("Conversation opened")).toBeNull();
    });

    it("opens the context menu on a right-click and closes the conversation for real", async () => {
        const user = userEvent.setup();
        const server = installPage();
        server.respond("POST", "/admin/v1/orgs/org_1/conversations/conv_q1/close", {
            status: 200,
            body: { ...QUEUE_OLD, status: "closed" },
        });
        server.install();
        build();

        await screen.findByText("Ana Old");
        const row = document.querySelector('[data-conversation-id="conv_q1"]') as HTMLElement;
        const handled = fireEvent.contextMenu(row, { clientX: 120, clientY: 140 });
        expect(handled).toBe(false);

        const menu = await screen.findByRole("menu", { name: "Conversation actions" });
        expect(within(menu).getByRole("menuitem", { name: "Take over conversation" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Assign" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Close" })).toBeInTheDocument();
        expect(within(menu).queryByRole("menuitem", { name: "Reopen" })).toBeNull();
        expect(within(menu).getByRole("menuitem", { name: "Hand back to assistant" })).toBeInTheDocument();

        await user.click(within(menu).getByRole("menuitem", { name: "Close" }));

        await waitFor(() => {
            expect(
                server.callsFor("POST", "/admin/v1/orgs/org_1/conversations/conv_q1/close"),
            ).toHaveLength(1);
        });
        expect(screen.queryByRole("menu")).toBeNull();
    });

    it("hides handback in the context menu of an assistant-less conversation", async () => {
        const withoutAssistant = conversation({
            id: "conv_na",
            client_name: "Ana Without",
            agent_id: null,
            agent_name: null,
            status: "transferred",
            assignee_id: "actor_1",
            assignee: { id: "actor_1", name: "Marina Souza" },
        });
        installPage({ items: [withoutAssistant], counts: COUNTS, next_cursor: null });
        build();

        await screen.findByText("Ana Without");
        const row = document.querySelector('[data-conversation-id="conv_na"]') as HTMLElement;
        fireEvent.contextMenu(row, { clientX: 120, clientY: 140 });
        const menu = await screen.findByRole("menu", { name: "Conversation actions" });
        expect(within(menu).queryByRole("menuitem", { name: "Hand back to assistant" })).toBeNull();
        expect(within(menu).getByRole("menuitem", { name: "Assign" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Close" })).toBeInTheDocument();
    });

    it("shows the no-assistant error when handback in the context menu answers 409", async () => {
        const user = userEvent.setup();
        const server = installPage();
        server.respond(
            "POST",
            "/admin/v1/orgs/org_1/conversations/conv_h1/handback",
            apiError(409, "conversation_without_assistant", "no assistant"),
        );
        server.install();
        build();

        await screen.findByText("Marina Human");
        const row = document.querySelector('[data-conversation-id="conv_h1"]') as HTMLElement;
        fireEvent.contextMenu(row, { clientX: 120, clientY: 140 });
        const menu = await screen.findByRole("menu", { name: "Conversation actions" });
        await user.click(within(menu).getByRole("menuitem", { name: "Hand back to assistant" }));

        expect(
            await screen.findByText("This conversation has no assistant to hand back to."),
        ).toBeInTheDocument();
        expect(
            server.callsFor("POST", "/admin/v1/orgs/org_1/conversations/conv_h1/handback"),
        ).toHaveLength(1);
    });

    it("moves the selection with the keyboard and opens with Enter", async () => {
        installPage();
        build();

        await screen.findByText("Ana Old");
        const list = screen.getByLabelText("Customer service");
        list.focus();
        fireEvent.keyDown(list, { key: "ArrowDown" });
        fireEvent.keyDown(list, { key: "Enter" });

        expect(await screen.findByText("Conversation opened")).toBeInTheDocument();
    });

    it("loads more with the next cursor", async () => {
        const user = userEvent.setup();
        const extra = conversation({ id: "conv_extra", client_name: "Extra Person" });
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", (call) =>
                call.url.includes("cursor=cur_2")
                    ? { status: 200, body: { items: [extra], counts: COUNTS, next_cursor: null } }
                    : { status: 200, body: { ...PAGE, next_cursor: "cur_2" } },
            )
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream: openStream() })
            .install();
        build();

        await screen.findByText("Ana Old");
        await user.click(screen.getByRole("button", { name: "Load more" }));

        expect(await screen.findByText("Extra Person")).toBeInTheDocument();
        expect(
            server
                .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                .some((call) => call.url.includes("cursor=cur_2")),
        ).toBe(true);
    });

    it("shows the welcome state when the organization has no conversation", async () => {
        installPage({ items: [], counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 }, next_cursor: null });
        build();

        expect(
            await screen.findByRole("heading", { name: "Customer conversations land here" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "More information" })).toBeInTheDocument();
        expect(screen.queryByText("No results")).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "See channels" })).not.toBeInTheDocument();
    });

    it("sends an administrator from the welcome state to the channels", async () => {
        access.canAdmin = true;
        installPage({ items: [], counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 }, next_cursor: null });
        build();

        fireEvent.click(await screen.findByRole("button", { name: "See channels" }));

        expect(await screen.findByText("Channels opened")).toBeInTheDocument();
    });

    it("offers to clear the filters when the empty result comes from a search", async () => {
        installPage({ items: [], next_cursor: null });
        build();

        await screen.findByText("Customer conversations land here");
        fireEvent.change(screen.getByLabelText("Search conversations"), {
            target: { value: "ana" },
        });

        expect(await screen.findByText("No results")).toBeInTheDocument();
        expect(screen.getByText("No conversation found for “ana”.")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "More information" })).not.toBeInTheDocument();

        fireEvent.click(
            within(screen.getByRole("region", { name: "No results" })).getByRole("button", {
                name: "Clear filters",
            }),
        );

        expect(await screen.findByText("Customer conversations land here")).toBeInTheDocument();
        expect(screen.getByLabelText("Search conversations")).toHaveValue("");
    });

    it("shows the empty state with the queue action for mine", async () => {
        const user = userEvent.setup();
        const server = installPage({
            items: [],
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        const { container } = build();

        await screen.findByText("Customer conversations land here");
        await user.click(screen.getByRole("tab", { name: /With you/ }));

        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("assignee=me")),
            ).toBe(true);
        });
        expect(await screen.findByText("No conversation assigned to you")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "See department queue" })).toBeInTheDocument();
        expect(container.querySelector(".poph-list-empty--welcome")).not.toBeNull();
        expect(screen.queryByText("No results")).toBeNull();
    });

    it("never renders a closed assigned conversation in mine and shows the mine empty state", async () => {
        const user = userEvent.setup();
        const closedMine = conversation({
            id: "conv_cm1",
            client_name: "Marcos Closed Mine",
            status: "closed",
            assignee_id: "actor_1",
            assignee: { id: "actor_1", name: "Marina Souza" },
            closed_by_name: "Marina Souza",
        });
        installPage({
            items: [closedMine],
            counts: { all: 1, queue: 0, mine: 1, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        build();

        await screen.findByRole("button", { name: /Closed today/ });
        await user.click(screen.getByRole("tab", { name: /With you/ }));

        expect(await screen.findByText("No conversation assigned to you")).toBeInTheDocument();
        expect(screen.queryByText("Marcos Closed Mine")).toBeNull();
    });

    it("keeps a closed assigned conversation out of mine under search and popover filters", async () => {
        const user = userEvent.setup();
        const closedMine = conversation({
            id: "conv_cm2",
            client_name: "Marcos Closed Mine",
            status: "closed",
            assignee_id: "actor_1",
            assignee: { id: "actor_1", name: "Marina Souza" },
            closed_by_name: "Marina Souza",
        });
        installPage({
            items: [ACTIVE_HUMAN, closedMine],
            counts: { all: 2, queue: 0, mine: 1, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        build();

        await screen.findByText("Marina Human");
        await user.click(screen.getByRole("tab", { name: /With you/ }));

        expect(await screen.findByText("Marina Human")).toBeInTheDocument();
        expect(screen.queryByText("Marcos Closed Mine")).toBeNull();

        fireEvent.change(screen.getByLabelText("Search conversations"), {
            target: { value: "Marcos" },
        });
        await waitFor(() => {
            expect(screen.queryByText("Marcos Closed Mine")).toBeNull();
        });

        await user.click(screen.getByRole("button", { name: "Filters" }));
        const panel = screen.getByRole("dialog", { name: "Filters" });
        await user.selectOptions(within(panel).getByLabelText("Status"), "closed");

        await waitFor(() => {
            expect(screen.queryByText("Marcos Closed Mine")).toBeNull();
        });
    });

    it("shows the department name as the panel title when entered with the department parameter", async () => {
        const user = userEvent.setup();
        const server = installPage();
        const view = build("/orgs/org_1/inbox?department=dep_1");

        expect(
            await screen.findByRole("heading", { level: 1, name: "Reception" }),
        ).toBeInTheDocument();
        expect(
            view.container.querySelector(".poph-department-avatar--tone-1"),
        ).not.toBeNull();
        expect(
            view.container.querySelector(".poph-department-avatar")?.textContent,
        ).toBe("R");
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("department=dep_1")),
            ).toBe(true);
        });

        await user.click(screen.getByRole("button", { name: /All departments/ }));

        expect(
            await screen.findByRole("heading", { level: 1, name: "Customer service" }),
        ).toBeInTheDocument();
    });

    it("selects the queue tab from the scope parameter", async () => {
        const server = installPage();
        build("/orgs/org_1/inbox?scope=queue");

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: /^In queue/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
        expect(screen.getByRole("tab", { name: /^All/ })).toHaveAttribute(
            "aria-selected",
            "false",
        );
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("queue=true")),
            ).toBe(true);
        });
    });

    it("selects the mine tab from the scope parameter", async () => {
        const server = installPage();
        build("/orgs/org_1/inbox?scope=mine");

        expect(await screen.findByText("Marina Human")).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: /With you/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("assignee=me")),
            ).toBe(true);
        });
    });

    it("selects the ai tab from the scope parameter", async () => {
        const server = installPage();
        build("/orgs/org_1/inbox?scope=ai");

        expect(await screen.findByText("Juliana AI")).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: /With AI/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some(
                        (call) =>
                            call.url.includes("unassigned=true") &&
                            call.url.includes("status=open"),
                    ),
            ).toBe(true);
        });
    });

    it("keeps the all tab when the scope parameter is invalid", async () => {
        const server = installPage();
        build("/orgs/org_1/inbox?scope=bogus");

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: /^All/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
        expect(screen.getByLabelText("Waiting for an attendant")).toBeInTheDocument();
        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/conversations");
        expect(calls.some((call) => call.url.includes("queue=true"))).toBe(false);
        expect(calls.some((call) => call.url.includes("assignee=me"))).toBe(false);
        expect(calls.some((call) => call.url.includes("unassigned=true"))).toBe(false);
    });

    it("combines the department and scope parameters on load", async () => {
        const server = installPage();
        build("/orgs/org_1/inbox?department=dep_1&scope=queue");

        expect(
            await screen.findByRole("heading", { level: 1, name: "Reception" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: /^In queue/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some(
                        (call) =>
                            call.url.includes("department=dep_1") &&
                            call.url.includes("queue=true"),
                    ),
            ).toBe(true);
        });
    });

    it("writes and removes the scope parameter as the tab changes", async () => {
        const user = userEvent.setup();
        installPage();
        buildWithProbe("/orgs/org_1/inbox?scope=queue");

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();
        expect(screen.getByTestId("location-search")).toHaveTextContent("scope=queue");

        await user.click(screen.getByRole("tab", { name: /^All/ }));

        await waitFor(() => {
            expect(screen.getByTestId("location-search")).not.toHaveTextContent("scope=");
        });
        expect(screen.getByRole("tab", { name: /^All/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );

        await user.click(screen.getByRole("tab", { name: /With you/ }));

        await waitFor(() => {
            expect(screen.getByTestId("location-search")).toHaveTextContent("scope=mine");
        });
        expect(screen.getByRole("tab", { name: /With you/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
    });

    it("keeps the scope parameter when the department is cleared", async () => {
        const user = userEvent.setup();
        installPage();
        buildWithProbe("/orgs/org_1/inbox?department=dep_1&scope=mine");

        expect(
            await screen.findByRole("heading", { level: 1, name: "Reception" }),
        ).toBeInTheDocument();
        expect(screen.getByTestId("location-search")).toHaveTextContent("scope=mine");

        await user.click(screen.getByRole("button", { name: /All departments/ }));

        await waitFor(() => {
            expect(screen.getByTestId("location-search")).not.toHaveTextContent("department=");
        });
        expect(screen.getByTestId("location-search")).toHaveTextContent("scope=mine");
        expect(screen.getByRole("tab", { name: /With you/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
    });

    it("shows the general title in the all departments view", async () => {
        installPage();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Customer service" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: /All departments/ })).toBeNull();
    });

    it("shows the queue empty state with the welcome pattern and its own texts", async () => {
        const user = userEvent.setup();
        installPage({
            items: [],
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        const { container } = build();

        await screen.findByText("Customer conversations land here");
        await user.click(screen.getByRole("tab", { name: /In queue/ }));

        expect(
            await screen.findByRole("heading", { name: "No conversation in the queue" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/transferred to this department/)).toBeInTheDocument();
        expect(screen.queryByText("No results")).toBeNull();
        expect(container.querySelector(".poph-list-empty--welcome")).not.toBeNull();
        expect(container.querySelector(".poph-list-empty__icon svg")).not.toBeNull();

        await user.click(screen.getByRole("button", { name: "See all conversations" }));
        expect(await screen.findByText("Customer conversations land here")).toBeInTheDocument();
    });

    it("shows the ai empty state with the welcome pattern and its own texts", async () => {
        const user = userEvent.setup();
        installPage({
            items: [],
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        const { container } = build();

        await screen.findByText("Customer conversations land here");
        await user.click(screen.getByRole("tab", { name: /With AI/ }));

        expect(
            await screen.findByRole("heading", { name: "No conversation with the AI" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/handled by the AI/)).toBeInTheDocument();
        expect(screen.queryByText("No results")).toBeNull();
        expect(container.querySelector(".poph-list-empty--welcome")).not.toBeNull();

        await user.click(screen.getByRole("button", { name: "See all conversations" }));
        expect(await screen.findByText("Customer conversations land here")).toBeInTheDocument();
    });

    it("shows the closed empty state from the closed tab", async () => {
        const user = userEvent.setup();
        installPage({
            items: [],
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        build();

        await screen.findByText("Customer conversations land here");
        await user.click(screen.getByRole("tab", { name: /Closed/ }));

        expect(
            await screen.findByRole("heading", { name: "No closed conversation" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/Nothing has been closed yet/)).toBeInTheDocument();
    });

    it("shows the closed empty state with the welcome pattern and its own texts", async () => {
        const user = userEvent.setup();
        installPage({
            items: [],
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            next_cursor: null,
        });
        const { container } = build();

        await screen.findByText("Customer conversations land here");
        await user.click(screen.getByRole("button", { name: "Filters" }));
        const panel = screen.getByRole("dialog", { name: "Filters" });
        await user.selectOptions(within(panel).getByLabelText("Status"), "closed");

        expect(
            await screen.findByRole("heading", { name: "No closed conversation" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/Closed conversations appear here/)).toBeInTheDocument();
        expect(screen.queryByText("No results")).toBeNull();
        expect(container.querySelector(".poph-list-empty--welcome")).not.toBeNull();

        await user.click(screen.getByRole("button", { name: "See open conversations" }));
        expect(await screen.findByText("Customer conversations land here")).toBeInTheDocument();
    });

    it("shows the error state and retries the request", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", () => {
                attempts += 1;
                return attempts === 1
                    ? apiError(500, "store", "boom")
                    : { status: 200, body: PAGE };
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream: openStream() })
            .install();
        build();

        expect(await screen.findByText("Could not load the conversations")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Try again" }));

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/conversations")).toHaveLength(2);
    });

    it("shows the denied state on a forbidden response", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", {
                status: 403,
                body: { code: "forbidden", message: "no access", details: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream: openStream() })
            .install();
        build();

        expect(
            await screen.findByText("You do not have access to this department"),
        ).toBeInTheDocument();
    });

    it("keeps the reconnecting banner until the feed opens again", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", { status: 200, body: PAGE })
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", () => {
                attempts += 1;
                return attempts === 1
                    ? { status: 200, stream: textStream([]) }
                    : { status: 200, stream: openStream() };
            })
            .install();
        build();

        expect(
            await screen.findByText("Real-time connection interrupted. Reconnecting automatically…"),
        ).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(1);

        await user.click(screen.getByRole("button", { name: "Reconnect now" }));

        await waitFor(() => {
            expect(
                screen.queryByText("Real-time connection interrupted. Reconnecting automatically…"),
            ).not.toBeInTheDocument();
        });
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(2);
    });

    it("refreshes the list once when the event stream opens again", async () => {
        let events = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", () => ({
                status: 200,
                body: PAGE,
            }))
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", () => {
                events += 1;
                return events === 1
                    ? { status: 200, stream: textStream([]) }
                    : { status: 200, stream: openStream() };
            })
            .install();
        build();

        expect(await screen.findByText("Ana Old")).toBeInTheDocument();
        await waitFor(
            () =>
                expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(2),
            { timeout: 3000 },
        );
        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/conversations")).toHaveLength(2),
        );
        await new Promise((resolve) => setTimeout(resolve, 150));
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/conversations")).toHaveLength(2);
    });

    it("patches list avatars from conversation.avatar events without refetching or moving scroll and clears on null", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        const avatarItem = conversation({
            id: "conv_avatar",
            client_name: "Ana Photo",
            integration_id: "int_1",
            external_peer: "5511000000000",
            avatar_version: "v1",
        });
        const page = {
            items: [avatarItem],
            counts: { all: 1, queue: 0, mine: 0, ai: 1, unread: 0, closed: 0 },
            next_cursor: null,
        };
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_avatar/avatar", (call) => ({
                status: 200,
                text: call.url.includes("v=v2") ? "second" : "first",
                headers: {
                    "content-type": "image/png",
                    "cache-control": "private, max-age=60",
                    etag: call.url.includes("v=v2") ? '"v2"' : '"v1"',
                },
            }))
            .respond("GET", "/admin/v1/orgs/org_1/conversations", { status: 200, body: page })
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream })
            .install();
        const { container } = build();

        await screen.findByText("Ana Photo");
        await waitFor(() => {
            expect(
                container.querySelector(".poph-conv-item__avatar img")?.getAttribute("src"),
            ).toBe("blob:avatar-1");
        });
        const listCalls = () =>
            server.calls.filter((call) =>
                call.url.startsWith("/admin/v1/orgs/org_1/conversations?"),
            );
        const avatarCalls = () =>
            server.calls.filter((call) => call.url.includes("/avatar?"));
        expect(listCalls()).toHaveLength(1);
        expect(avatarCalls()).toHaveLength(1);
        const listwrap = container.querySelector(".poph-inbox-listwrap") as HTMLElement;
        listwrap.scrollTop = 30;
        expect(listwrap.scrollTop).toBe(30);

        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 20\nevent: conversation.avatar\ndata: {"seq":20,"conversation_id":"conv_avatar","kind":"conversation.avatar","payload":{"kind":"contact","version":"v2"}}\n\n',
                ),
            );
        });
        await waitFor(() => {
            expect(
                container.querySelector(".poph-conv-item__avatar img")?.getAttribute("src"),
            ).toBe("blob:avatar-2");
        });
        await new Promise((resolve) => setTimeout(resolve, 250));
        expect(listCalls()).toHaveLength(1);
        expect(avatarCalls()).toHaveLength(2);
        expect(avatarCalls()[1]?.url).toContain("kind=contact&v=v2");
        expect(container.querySelector(".poph-inbox-skeleton")).toBeNull();
        expect(container.querySelector(".poph-inbox-listwrap")).toBe(listwrap);
        expect(listwrap.scrollTop).toBe(30);

        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 21\nevent: conversation.avatar\ndata: {"seq":21,"conversation_id":"conv_avatar","kind":"conversation.avatar","payload":{"kind":"contact","version":null}}\n\n',
                ),
            );
        });
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__avatar img")).toBeNull();
        });
        expect(container.querySelector(".sofa-avatar__initials")?.textContent).toBe("AP");
        expect(listCalls()).toHaveLength(1);
        expect(avatarCalls()).toHaveLength(2);
        expect(listwrap.scrollTop).toBe(30);
    });

    it("never fetches avatars for site conversations in the list", async () => {
        const siteItem = conversation({
            id: "conv_site",
            channel: "site",
            external_peer: "site-peer",
            integration_id: "int_1",
            avatar_version: "v1",
        });
        const page = {
            items: [siteItem],
            counts: { all: 1, queue: 0, mine: 0, ai: 1, unread: 0, closed: 0 },
            next_cursor: null,
        };
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_site/avatar", {
                status: 200,
                text: "should-not-be-requested",
                headers: { "cache-control": "private, max-age=60" },
            })
            .respond("GET", "/admin/v1/orgs/org_1/conversations", { status: 200, body: page })
            .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream: openStream() })
            .install();
        const { container } = build();

        await screen.findByText("Ana Paula");
        expect(container.querySelectorAll(".poph-conv-item__avatar img")).toHaveLength(0);
        expect(container.querySelectorAll(".sofa-avatar__initials")).toHaveLength(1);
        expect(server.calls.filter((call) => call.url.includes("/avatar"))).toHaveLength(0);
    });

    it("keeps the install banner and the compact permission prompt out of the desktop list", async () => {
        vi.stubGlobal("Notification", {
            permission: "default",
            requestPermission: vi.fn(async () => "default"),
        });
        installPage();
        build();

        await screen.findByText("Juliana AI");
        expect(screen.queryByText("Turn on alerts?")).toBeNull();
        expect(screen.queryByRole("button", { name: "Enable" })).toBeNull();

        const event = new Event("beforeinstallprompt", { cancelable: true }) as InstallPromptEvent;
        event.prompt = vi.fn(async () => undefined);
        event.userChoice = Promise.resolve({ outcome: "dismissed", platform: "web" });
        act(() => {
            window.dispatchEvent(event);
        });

        expect(
            screen.queryByText("Install the app on this device for quick access and alerts."),
        ).toBeNull();
    });
});

describe("Inbox list via number", () => {
    function whatsapp(id: string, phone: string) {
        return {
            id,
            agent_id: "agt_1",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        };
    }

    function serverFor(integrations: ReturnType<typeof whatsapp>[]) {
        const item = conversation({
            id: "conv_via",
            integration_id: "int_1",
            client_name: "Ana Via",
            channel: "whatsapp",
        });
        return new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", {
                status: 200,
                body: {
                    items: [item],
                    counts: { all: 1, queue: 0, mine: 0, ai: 1, unread: 0, closed: 0 },
                    next_cursor: null,
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: DEPARTMENTS,
            })
            .respond("GET", "/admin/v1/orgs/org_1/events", {
                status: 200,
                stream: openStream(),
            })
            .respond("GET", "/admin/v1/orgs/org_1/integrations", {
                status: 200,
                body: { items: integrations, next_cursor: null },
            })
            .install();
    }

    it("shows via number when the organization has two WhatsApp numbers", async () => {
        const server = serverFor([
            whatsapp("int_1", "5521973900086"),
            whatsapp("int_2", "+5511999999999"),
        ]);
        build();

        expect(await screen.findByText("Ana Via")).toBeInTheDocument();
        expect(await screen.findByText("via +55 (21) 97390-0086")).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/integrations")).toHaveLength(1);
    });

    it("hides via number when the organization has only one WhatsApp number", async () => {
        const server = serverFor([whatsapp("int_1", "5521973900086")]);
        build();

        expect(await screen.findByText("Ana Via")).toBeInTheDocument();
        await waitFor(() => {
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/integrations")).toHaveLength(1);
        });
        expect(screen.queryByText(/via \+55/)).toBeNull();
    });

    it("shows the member WhatsApp label and keeps via number on a member line", async () => {
        const item = conversation({
            id: "conv_member",
            integration_id: "int_1",
            client_name: "Ana Member",
            status: "open",
            assignee_id: null,
            agent_id: null,
            agent_name: null,
            agent: null,
            channel_owner_actor_id: "user:alice",
            last_message: {
                text: "Hello there",
                at: NOW - 60_000,
                origin: "agent",
                author_name: "Bia",
            },
        });
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations", {
                status: 200,
                body: {
                    items: [item],
                    counts: { all: 1, queue: 0, mine: 0, ai: 1, unread: 0, closed: 0 },
                    next_cursor: null,
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: DEPARTMENTS,
            })
            .respond("GET", "/admin/v1/orgs/org_1/events", {
                status: 200,
                stream: openStream(),
            })
            .respond("GET", "/admin/v1/orgs/org_1/integrations", {
                status: 200,
                body: {
                    items: [
                        whatsapp("int_1", "5521973900086"),
                        whatsapp("int_2", "+5511999999999"),
                    ],
                    next_cursor: null,
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 200,
                body: {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:alice"],
                            actors: [{ actor_id: "user:alice", display_name: "Alice Prado" }],
                        },
                    ],
                    next_cursor: null,
                },
            })
            .install();
        build();

        expect(await screen.findByText("Ana Member")).toBeInTheDocument();
        expect(await screen.findByText("Alice Prado's WhatsApp:")).toBeInTheDocument();
        expect(screen.getByText("Alice Prado's WhatsApp")).toHaveClass(
            "poph-conv-item__member",
        );
        expect(await screen.findByText("via +55 (21) 97390-0086")).toBeInTheDocument();
        const link = screen
            .getByText("Ana Member")
            .closest("a.poph-conv-item__row") as HTMLElement;
        expect(link.getAttribute("title")).toContain("Alice Prado's WhatsApp");
        expect(screen.queryByText(/No assistant/)).toBeNull();
    });
});
