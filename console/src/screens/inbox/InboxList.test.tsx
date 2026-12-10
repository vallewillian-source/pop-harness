import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within, cleanup } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InboxList } from "./InboxList";
import { FakeServer, apiError, textStream, type Call } from "../../testing/server";

const access = vi.hoisted(() => ({ canAdmin: false }));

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
        canWrite: true,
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
    counts: { all: 6, queue: 0, mine: 0, ai: 0, unread: 0 },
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

function namesIn(section: HTMLElement): string[] {
    return Array.from(section.querySelectorAll(".poph-conv-item__name")).map(
        (element) => element.textContent ?? "",
    );
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
    Element.prototype.scrollIntoView = vi.fn();
});

afterEach(() => {
    vi.unstubAllGlobals();
    access.canAdmin = false;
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
            screen.getByRole("button", { name: "Unread — Clear" }),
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
            expect(screen.queryByRole("button", { name: "Unread — Clear" })).toBeNull();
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
        installPage({ items: [], counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0 }, next_cursor: null });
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
        installPage({ items: [], counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0 }, next_cursor: null });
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
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0 },
            next_cursor: null,
        });
        build();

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
});
