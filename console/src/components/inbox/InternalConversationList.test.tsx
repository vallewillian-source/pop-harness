import { describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InternalConversationList } from "./InternalConversationList";
import { InternalInboxProvider } from "./internalInbox";
import { FakeServer } from "../../testing/server";
import type { InternalConversation } from "../../api/internalChat";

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
                id: "user:me",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: false,
    }),
}));

const NOW = 1_760_000_000_000;

const DIRECT: InternalConversation = {
    id: "conv_d",
    org_id: "org_1",
    channel: "internal",
    title: null,
    type: "direct",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
    ],
    created_at: NOW,
    updated_at: NOW + 2,
    last_message_at: NOW + 2,
};

const GROUP: InternalConversation = {
    id: "conv_g",
    org_id: "org_1",
    channel: "internal",
    title: "Reception shift",
    type: "group",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
        { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
    ],
    created_at: NOW,
    updated_at: NOW + 3,
    last_message_at: NOW + 3,
};

function heldStream(): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start() {
            return undefined;
        },
    });
}

function install(page: unknown = { items: [DIRECT, GROUP], next_cursor: null }): FakeServer {
    return new FakeServer()
        .respond("GET", "/internal-conversations?limit=200", { status: 200, body: page })
        .respond("GET", "/members", {
            status: 200,
            body: {
                items: [
                    {
                        department_id: "dep_1",
                        actor_ids: ["user:me", "user:leo", "user:bia", "user:carlos"],
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", "/departments", {
            status: 200,
            body: {
                items: [
                    {
                        id: "dep_1",
                        org_id: "org_1",
                        name: "Reception",
                        description: "",
                        status: "active",
                        created_at: 1,
                        updated_at: 1,
                        version: 1,
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", "/events", { status: 200, stream: heldStream() })
        .install();
}

function build() {
    render(
        <MemoryRouter initialEntries={["/orgs/org_1/inbox/internal"]}>
            <Routes>
                <Route
                    path="/orgs/:orgId/inbox/internal"
                    element={
                        <InternalInboxProvider>
                            <InternalConversationList />
                        </InternalInboxProvider>
                    }
                />
            </Routes>
        </MemoryRouter>,
    );
}

describe("InternalConversationList", () => {
    it("renders one-to-one and group rows with the member department", async () => {
        install();
        build();

        expect(await screen.findByText("Reception shift")).toBeInTheDocument();
        expect(screen.getByText("Group · 3 participants")).toBeInTheDocument();
        expect(screen.getByText("leo")).toBeInTheDocument();
        expect(screen.getByText("Direct conversation · Reception")).toBeInTheDocument();
        expect(
            within(screen.getByRole("tab", { name: /^All/ })).getByText("2"),
        ).toBeInTheDocument();
    });

    it("filters by the colleague name", async () => {
        const user = userEvent.setup();
        install();
        build();

        await screen.findByText("Reception shift");
        await user.type(screen.getByRole("searchbox"), "Bia");

        expect(screen.getByText("Reception shift")).toBeInTheDocument();
        expect(screen.queryByText("leo")).toBeNull();
    });

    it("opens the new conversation modal from the header", async () => {
        const user = userEvent.setup();
        install();
        build();

        await screen.findByText("Reception shift");
        await user.click(screen.getByRole("button", { name: "New conversation" }));

        expect(screen.getByRole("heading", { name: "New internal conversation" })).toBeInTheDocument();
    });

    it("shows the empty state with the new conversation action", async () => {
        install({ items: [], next_cursor: null });
        build();

        expect(await screen.findByText("No internal conversation yet")).toBeInTheDocument();
        expect(screen.getAllByRole("button", { name: "New conversation" }).length).toBeGreaterThan(0);
    });
});
