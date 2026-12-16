import { afterEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InternalConversationList } from "./InternalConversationList";
import { INTERNAL_LIST_REFRESH_MS, InternalInboxProvider } from "./internalInbox";
import { FakeServer } from "../../testing/server";
import type { InternalConversation, InternalMessage } from "../../api/internalChat";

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

const PREVIEWED: InternalConversation = {
    id: "conv_p",
    org_id: "org_1",
    channel: "internal",
    title: "Reception handoff",
    type: "group",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
        { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
    ],
    created_at: NOW,
    updated_at: NOW + 4,
    last_message_at: NOW + 4,
    last_message: {
        id: "msg_p",
        author_id: "user:me",
        author_name: "Marina Server",
        text: "Reception opens at eight",
        created_at: NOW + 4,
    },
};

const THREAD: InternalConversation = {
    ...DIRECT,
    id: "conv_t",
    last_message: {
        id: "msg_list",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "From the list",
        created_at: NOW + 2,
    },
};

const THREAD_MESSAGES: InternalMessage[] = [
    {
        id: "msg_thread",
        org_id: "org_1",
        conversation_id: "conv_t",
        channel: "internal",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "From the thread",
        created_at: NOW + 10,
    },
];

const STALE_THREAD: InternalConversation = {
    ...DIRECT,
    id: "conv_s",
    last_message: {
        id: "msg_list_new",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Newest from the list",
        created_at: NOW + 20,
    },
};

const STALE_THREAD_MESSAGES: InternalMessage[] = [
    {
        id: "msg_thread_old",
        org_id: "org_1",
        conversation_id: "conv_s",
        channel: "internal",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Older from the thread",
        created_at: NOW + 5,
    },
];

const DEFAULT_PAGE = { items: [DIRECT, GROUP, PREVIEWED], next_cursor: null };

function heldStream(): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start() {
            return undefined;
        },
    });
}

type ServerOptions = {
    messages?: Record<string, InternalMessage[]>;
    stream?: ReadableStream<Uint8Array>;
};

function install(page: unknown = DEFAULT_PAGE, options: ServerOptions = {}): FakeServer {
    const listPage = typeof page === "function" ? (page as () => unknown) : () => page;
    const server = new FakeServer()
        .respond("GET", "/internal-conversations?limit=200", () => ({
            status: 200,
            body: listPage(),
        }))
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
        .respond("GET", "/events", { status: 200, stream: options.stream ?? heldStream() });
    for (const [conversationId, items] of Object.entries(options.messages ?? {})) {
        server.respond("GET", `${conversationId}/messages`, {
            status: 200,
            body: { items, next_cursor: null },
        });
    }
    return server.install();
}

function build(path = "/orgs/org_1/inbox/internal") {
    render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route
                    path="/orgs/:orgId/inbox/internal/*"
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

function row(conversationId: string): HTMLElement {
    const element = document.querySelector<HTMLElement>(
        `[data-conversation-id="${conversationId}"]`,
    );
    if (element === null) throw new Error(`row ${conversationId} not rendered`);
    return element;
}

afterEach(() => {
    vi.useRealTimers();
});

describe("InternalConversationList", () => {
    it("renders one-to-one and group rows with the member department", async () => {
        install();
        build();

        expect(await screen.findByText("Reception shift")).toBeInTheDocument();
        expect(screen.getByText("Group · 3 participants")).toBeInTheDocument();
        expect(screen.getByText("leo")).toBeInTheDocument();
        expect(screen.getByText("Direct conversation · Reception")).toBeInTheDocument();
        expect(
            within(screen.getByRole("tab", { name: /^All/ })).getByText("3"),
        ).toBeInTheDocument();
    });

    it("gives internal-user avatars the members identity border treatment", async () => {
        install();
        build();

        expect(await screen.findByText("Reception shift")).toBeInTheDocument();
        const avatar = row("conv_g").querySelector(".poph-conv-item__avatar") as HTMLElement;
        expect(avatar).not.toBeNull();
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(false);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toContain("members");
    });

    it("shows the last message preview without opening the conversation", async () => {
        const fake = install();
        build();

        expect(await screen.findByText("Reception handoff")).toBeInTheDocument();
        expect(screen.getByText("Reception opens at eight")).toBeInTheDocument();
        expect(within(row("conv_p")).getByText("Marina Server:")).toBeInTheDocument();
        expect(within(row("conv_p")).queryByText("Marina Souza:")).toBeNull();
        expect(row("conv_p").querySelector(".poph-conv-item__preview--meta")).toBeNull();
        expect(fake.callsFor("GET", "/messages")).toHaveLength(0);
    });

    it("keeps the meta fallback when the conversation has no last message", async () => {
        install();
        build();

        await screen.findByText("Reception shift");
        expect(within(row("conv_d")).getByText("Direct conversation · Reception")).toHaveClass(
            "poph-conv-item__preview--meta",
        );
        expect(within(row("conv_g")).getByText("Group · 3 participants")).toHaveClass(
            "poph-conv-item__preview--meta",
        );
    });

    it("lets the opened thread preview override the list preview", async () => {
        install(
            { items: [THREAD], next_cursor: null },
            { messages: { conv_t: THREAD_MESSAGES } },
        );
        build("/orgs/org_1/inbox/internal/conv_t");

        expect(await screen.findByText("From the thread")).toBeInTheDocument();
        await waitFor(() => expect(screen.queryByText("From the list")).toBeNull());
    });

    it("keeps the newest list preview over a stale thread preview", async () => {
        const fake = install(
            { items: [STALE_THREAD], next_cursor: null },
            { messages: { conv_s: STALE_THREAD_MESSAGES } },
        );
        build("/orgs/org_1/inbox/internal/conv_s");

        await waitFor(() => {
            expect(fake.callsFor("GET", "conv_s/messages")).toHaveLength(1);
        });
        expect(within(row("conv_s")).getByText("Newest from the list")).toBeInTheDocument();
        expect(within(row("conv_s")).queryByText("Older from the thread")).toBeNull();
    });

    it("keeps the list preview when a live message arrives for a closed conversation", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        install(undefined, { stream });
        build();

        expect(await screen.findByText("Reception opens at eight")).toBeInTheDocument();
        await act(async () => {
            controller?.enqueue(
                new TextEncoder().encode(
                    `id: 7\nevent: message.created\ndata: ${JSON.stringify({
                        channel: "internal",
                        conversation_id: "conv_p",
                        message_id: "msg_live",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                    })}\n\n`,
                ),
            );
        });

        await waitFor(() => {
            expect(within(row("conv_p")).getByText("1")).toBeInTheDocument();
        });
        expect(within(row("conv_p")).getByText("Reception opens at eight")).toBeInTheDocument();
        expect(within(row("conv_p")).getByText("Marina Server:")).toBeInTheDocument();
        expect(within(row("conv_p")).queryByText("New message")).toBeNull();
    });

    it("shows the refetched preview after a live message", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        let page: { items: InternalConversation[]; next_cursor: null } = {
            items: [PREVIEWED],
            next_cursor: null,
        };
        const fake = install(() => page, { stream });
        build();

        expect(await screen.findByText("Reception opens at eight")).toBeInTheDocument();

        vi.useFakeTimers();
        await act(async () => {
            controller?.enqueue(
                new TextEncoder().encode(
                    `id: 8\nevent: message.created\ndata: ${JSON.stringify({
                        channel: "internal",
                        conversation_id: "conv_p",
                        message_id: "msg_refetch",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                    })}\n\n`,
                ),
            );
        });

        expect(within(row("conv_p")).getByText("Reception opens at eight")).toBeInTheDocument();
        expect(within(row("conv_p")).queryByText("New message")).toBeNull();

        page = {
            items: [
                {
                    ...PREVIEWED,
                    last_message: {
                        id: "msg_refetch",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                        text: "Live from the feed",
                        created_at: NOW + 5,
                    },
                },
            ],
            next_cursor: null,
        };

        await act(async () => {
            vi.advanceTimersByTime(INTERNAL_LIST_REFRESH_MS);
        });
        await act(async () => {
            vi.advanceTimersByTime(2_000);
        });

        expect(fake.callsFor("GET", "/internal-conversations?limit=200")).toHaveLength(2);
        expect(within(row("conv_p")).getByText("Live from the feed")).toBeInTheDocument();
        expect(within(row("conv_p")).getByText("Leo Mendes:")).toBeInTheDocument();
        expect(within(row("conv_p")).queryByText("New message")).toBeNull();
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

        expect(await screen.findByRole("heading", { name: "Talk with your team" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "More information" })).toBeInTheDocument();
        const actions = screen.getAllByRole("button", { name: "New conversation" });
        expect(actions).toHaveLength(2);
        await userEvent.setup().click(actions[1]!);
        expect(screen.getByRole("heading", { name: "New internal conversation" })).toBeInTheDocument();
    });

    it("shows the no results state for a search and clears it", async () => {
        const user = userEvent.setup();
        install();
        build();

        await screen.findByText("Reception shift");
        await user.type(screen.getByRole("searchbox"), "nobody");

        expect(await screen.findByText("No results")).toBeInTheDocument();
        expect(screen.getByText("No conversation found for “nobody”.")).toBeInTheDocument();
        expect(screen.queryByText("Talk with your team")).not.toBeInTheDocument();

        await user.click(
            within(screen.getByRole("region", { name: "No results" })).getByRole("button", {
                name: "Clear filters",
            }),
        );

        expect(await screen.findByText("Reception shift")).toBeInTheDocument();
        expect(screen.getByRole("searchbox")).toHaveValue("");
    });
});
