import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within, fireEvent } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InboxList } from "./InboxList";
import { FakeServer, apiError, textStream } from "../../testing/server";

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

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
        canAdmin: false,
    }),
}));

const DEPARTMENTS = {
    items: [
        { id: "dep_1", org_id: "org_1", name: "Reception", description: "", status: "active", created_at: 1, updated_at: 1, version: 1 },
        { id: "dep_2", org_id: "org_1", name: "Sales", description: "", status: "active", created_at: 1, updated_at: 1, version: 1 },
    ],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown>) {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agt_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: "Perfect, so can you confirm for Friday?",
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: Date.now() - 60_000,
        last_message_at: Date.now() - 60_000,
        unread: 2,
        ...overrides,
    };
}

const PAGE = {
    items: [
        conversation({}),
        conversation({
            id: "conv_2",
            client_name: "Carlos Menezes",
            status: "transferred",
            summary: "Bia transferred. I need to confirm.",
            unread: 3,
        }),
        conversation({
            id: "conv_3",
            client_name: "Juliana Prado",
            status: "open",
            assignee_id: "actor_1",
            summary: "Bia Attendant: Can I send the values?",
            unread: 0,
        }),
    ],
    next_cursor: null,
};

function installPage(page: unknown = PAGE) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/conversations", { status: 200, body: page })
        .respond("GET", "/admin/v1/orgs/org_1/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/admin/v1/orgs/org_1/events", { status: 200, stream: openStream() })
        .install();
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/inbox"]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox" element={<InboxList />} />
            </Routes>
        </MemoryRouter>,
    );
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Inbox list", () => {
    it("renders the conversations with the owner badge and unread counter", async () => {
        installPage();
        build();

        expect(await screen.findByText("Ana Paula")).toBeInTheDocument();
        expect(screen.getByText("Carlos Menezes")).toBeInTheDocument();
        expect(screen.getByText("Juliana Prado")).toBeInTheDocument();

        expect(screen.getByText("AI AGENT · Bia")).toBeInTheDocument();
        expect(screen.getByText("IN QUEUE · WAITING")).toBeInTheDocument();
        expect(screen.getByText("HUMAN · Marina Souza")).toBeInTheDocument();

        const first = screen.getByText("Ana Paula").closest("a");
        expect(first).not.toBeNull();
        expect(first).toHaveAttribute("href", "/orgs/org_1/inbox/conv_1");
        expect(within(first as HTMLElement).getByText("2")).toBeInTheDocument();
    });

    it("requests the department queue, unread and channel filters additively", async () => {
        const user = userEvent.setup();
        const server = installPage();
        build();

        await screen.findByText("Ana Paula");
        await user.click(screen.getByRole("button", { name: "Department queue" }));

        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("queue=true")),
            ).toBe(true);
        });

        await user.click(screen.getByRole("button", { name: "Unread" }));
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("unread=true")),
            ).toBe(true);
        });

        await user.selectOptions(screen.getByLabelText("Channel"), "whatsapp");
        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("channel=whatsapp") && call.url.includes("queue=true")),
            ).toBe(true);
        });
    });

    it("filters by department once the departments load", async () => {
        const user = userEvent.setup();
        const server = installPage();
        build();

        await screen.findByText("Ana Paula");
        await screen.findByRole("option", { name: "Reception" });
        await user.selectOptions(screen.getByLabelText("Department"), "dep_1");

        await waitFor(() => {
            expect(
                server
                    .callsFor("GET", "/admin/v1/orgs/org_1/conversations")
                    .some((call) => call.url.includes("department=dep_1")),
            ).toBe(true);
        });
    });

    it("shows the empty state when the list has no conversation", async () => {
        installPage({ items: [], next_cursor: null });
        build();

        expect(await screen.findByText("No conversation found")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
    });

    it("offers to clear the filters when the empty result comes from a search", async () => {
        installPage({ items: [], next_cursor: null });
        build();

        await screen.findByText("No conversation found");
        fireEvent.change(screen.getByLabelText("Search conversations"), {
            target: { value: "ana" },
        });

        expect(await screen.findByText("Clear filters")).toBeInTheDocument();
    });

    it("shows the empty state with the queue action for mine", async () => {
        const user = userEvent.setup();
        const server = installPage({ items: [], next_cursor: null });
        build();

        await screen.findByText("No conversation found");
        await user.click(screen.getByRole("button", { name: "Mine" }));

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

        expect(await screen.findByText("Ana Paula")).toBeInTheDocument();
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
