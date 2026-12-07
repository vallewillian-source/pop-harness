import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InternalChat } from "./InternalChat";
import { InboxWorkspace, InboxWorkspaceEmpty } from "./InboxWorkspace";
import { InternalInboxProvider } from "../../components/inbox/internalInbox";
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

function message(overrides: Partial<InternalMessage> = {}): InternalMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_d",
        channel: "internal",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Can you cover the 16h shift?",
        created_at: NOW + 1,
        ...overrides,
    };
}

const DIRECT_MESSAGES: InternalMessage[] = [
    message(),
    message({
        id: "msg_2",
        author_id: "user:me",
        author_name: "Marina Souza",
        text: "Yes, I can.",
        created_at: NOW + 2,
    }),
];

const GROUP_MESSAGES: InternalMessage[] = [
    message({
        id: "msg_g1",
        conversation_id: "conv_g",
        author_id: "user:bia",
        author_name: "Bia Costa",
        text: "Hello team",
        created_at: NOW + 1,
    }),
    message({
        id: "msg_g2",
        conversation_id: "conv_g",
        author_id: "user:me",
        author_name: "Marina Souza",
        text: "I can cover it",
        created_at: NOW + 2,
    }),
];

const PAGE = { items: [DIRECT, GROUP], next_cursor: null };

const MEMBERS = {
    items: [
        {
            department_id: "dep_1",
            actor_ids: ["user:me", "user:leo", "user:bia", "user:carlos"],
        },
    ],
    next_cursor: null,
};

const DEPARTMENTS = {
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
};

const SERVICE_PAGE = {
    items: [
        {
            id: "conv_service",
            org_id: "org_1",
            agent_id: "agent_1",
            channel: "whatsapp",
            status: "transferred",
            external_peer: "5511999990000",
            client_name: "Ana Paula",
            agent_name: "Bia",
            summary: "Check-up values",
            target_department_id: "dep_1",
            assignee_id: "user:me",
            version: 3,
            created_at: NOW,
            updated_at: NOW,
            last_message_at: NOW,
            unread: 1,
        },
    ],
    next_cursor: null,
};

const encoder = new TextEncoder();

function heldStream(): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start() {
            return undefined;
        },
    });
}

function server(options: {
    page?: unknown;
    directMessages?: InternalMessage[];
    groupMessages?: InternalMessage[];
    stream?: ReadableStream<Uint8Array>;
    listStatus?: number;
} = {}) {
    const direct = options.directMessages ?? DIRECT_MESSAGES;
    const group = options.groupMessages ?? GROUP_MESSAGES;
    const fake = new FakeServer()
        .respond("GET", "conv_d/messages", { status: 200, body: { items: direct, next_cursor: null } })
        .respond("GET", "conv_g/messages", { status: 200, body: { items: group, next_cursor: null } })
        .respond("POST", "/messages", (call) => ({
            status: 201,
            body: message({
                id: "msg_sent",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: String((call.body as { text?: string }).text ?? ""),
                created_at: NOW + 10,
            }),
        }))
        .respond("POST", "/read", {
            status: 200,
            body: {
                conversation_id: "conv_d",
                actor_id: "user:me",
                last_read_message_id: "msg_2",
                updated_at: NOW,
            },
        })
        .respond("POST", "/participants", {
            status: 200,
            body: {
                ...GROUP,
                participants: [
                    ...GROUP.participants,
                    { actor_id: "user:carlos", role: "member", added_at: NOW + 4 },
                ],
            },
        })
        .respond("DELETE", "/participants/", { status: 200, body: { ...GROUP } })
        .respond("POST", "/leave", {
            status: 200,
            body: { conversation_id: "conv_g", actor_id: "user:me", left: true },
        })
        .respond("GET", "/members", { status: 200, body: MEMBERS })
        .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/events", { status: 200, stream: options.stream ?? heldStream() })
        .respond("GET", "/internal-conversations?limit=200", () =>
            options.listStatus === 403
                ? { status: 403, body: { code: "forbidden", message: "no access", details: null } }
                : { status: 200, body: options.page ?? PAGE },
        )
        .respond("POST", "/internal-conversations", (call) => ({
            status: 201,
            body: {
                ...DIRECT,
                id: "conv_new",
                participants: [
                    ...DIRECT.participants,
                    { actor_id: "user:carlos", role: "member", added_at: NOW + 5 },
                ],
            },
            ...(call.body ? {} : {}),
        }))
        .respond("GET", "/conversations?limit=40&sort=recent", {
            status: 200,
            body: SERVICE_PAGE,
        })
        .install();
    return fake;
}

function build(path = "/orgs/org_1/inbox/internal") {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route
                    path="/orgs/:orgId/inbox"
                    element={
                        <InternalInboxProvider>
                            <InboxWorkspace />
                        </InternalInboxProvider>
                    }
                >
                    <Route index element={<InboxWorkspaceEmpty />} />
                    <Route path="internal" element={<InternalChat />} />
                    <Route path="internal/:conversationId" element={<InternalChat />} />
                </Route>
            </Routes>
        </MemoryRouter>,
    );
}

function thread() {
    const element = document.querySelector(".poph-internal-conv");
    if (!(element instanceof HTMLElement)) throw new Error("internal conversation not rendered");
    return within(element);
}

async function threadText(text: string): Promise<HTMLElement> {
    await waitFor(() => {
        expect(document.querySelector(".poph-internal-conv")).not.toBeNull();
    });
    return thread().findByText(text);
}

function drawer(): HTMLElement {
    const dialogs = screen.getAllByRole("dialog");
    const found = dialogs.find((dialog) => within(dialog).queryByText("Add colleague") !== null);
    if (found === undefined) throw new Error("participants drawer not found");
    return found;
}

function confirmButton(name: string): HTMLElement {
    const dialogs = screen.getAllByRole("dialog");
    for (const dialog of dialogs) {
        const button = Array.from(dialog.querySelectorAll("button")).find(
            (candidate) => candidate.textContent?.trim() === name,
        );
        if (button !== undefined) return button;
    }
    throw new Error(`confirm button ${name} not found`);
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
    vi.stubGlobal("matchMedia", (query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        addListener: vi.fn(),
        removeListener: vi.fn(),
        dispatchEvent: vi.fn(),
    }) as unknown as MediaQueryList);
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Internal chat", () => {
    it("lists the internal conversations of the actor with group and direct labels", async () => {
        server();
        build();

        expect(await screen.findByText("Reception shift")).toBeInTheDocument();
        expect(screen.getByText("leo")).toBeInTheDocument();
        expect(screen.getByText("Group · 3 participants")).toBeInTheDocument();
        expect(
            within(screen.getByRole("tab", { name: /^All/ })).getByText("2"),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New conversation" })).toBeInTheDocument();
    });

    it("splits direct conversations and groups in tabs", async () => {
        const user = userEvent.setup();
        server();
        build();

        await screen.findByText("Reception shift");
        await user.click(screen.getByRole("tab", { name: /^Groups/ }));

        expect(screen.getByText("Reception shift")).toBeInTheDocument();
        expect(screen.queryByText("leo")).toBeNull();

        await user.click(screen.getByRole("tab", { name: /^Direct/ }));

        expect(screen.getByText("leo")).toBeInTheDocument();
        expect(screen.queryByText("Reception shift")).toBeNull();
    });

    it("opens a conversation and shows its history", async () => {
        const user = userEvent.setup();
        const fake = server();
        build();

        await user.click((await screen.findByText("Reception shift")).closest("a")!);

        expect(await threadText("Hello team")).toBeInTheDocument();
        expect(thread().getByText("I can cover it")).toBeInTheDocument();
        expect(thread().getByText("Bia Costa")).toBeInTheDocument();
        expect(fake.callsFor("GET", "conv_g/messages")).toHaveLength(1);
    });

    it("sends a message with the composer", async () => {
        const user = userEvent.setup();
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        await user.type(screen.getByRole("textbox", { name: "Internal message" }), "On my way");
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(await threadText("On my way")).toBeInTheDocument();
        const sent = fake.callsFor("POST", "conv_d/messages");
        expect(sent).toHaveLength(1);
        expect(sent[0]?.body).toEqual({ text: "On my way" });
    });

    it("marks the conversation as read up to the last message", async () => {
        const user = userEvent.setup();
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Yes, I can.");
        await user.click(screen.getByRole("button", { name: "Mark as read" }));

        await waitFor(() => {
            expect(fake.callsFor("POST", "conv_d/read")).toHaveLength(1);
        });
        expect(fake.callsFor("POST", "conv_d/read")[0]?.body).toEqual({
            last_read_message_id: "msg_2",
        });
    });

    it("adds a participant from the drawer", async () => {
        const user = userEvent.setup();
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        await user.click(screen.getByRole("button", { name: "Participants" }));
        await user.selectOptions(screen.getByLabelText("Add colleague"), "user:carlos");
        await user.click(screen.getByRole("button", { name: "Add" }));

        await waitFor(() => {
            expect(fake.callsFor("POST", "conv_g/participants")).toHaveLength(1);
        });
        expect(fake.callsFor("POST", "conv_g/participants")[0]?.body).toEqual({
            actor_ids: ["user:carlos"],
        });
        expect(await screen.findByText("Reception shift · 4 participants")).toBeInTheDocument();
    });

    it("removes another participant as the creator of the group", async () => {
        const user = userEvent.setup();
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        await user.click(screen.getByRole("button", { name: "Participants" }));
        const row = within(drawer()).getByText("leo").closest("li") as HTMLElement;
        await user.click(within(row).getByRole("button", { name: "Remove" }));
        await user.click(confirmButton("Remove"));

        await waitFor(() => {
            expect(fake.callsFor("DELETE", "/participants/")).toHaveLength(1);
        });
        expect(fake.callsFor("DELETE", "/participants/")[0]?.url).toContain("user%3Aleo");
    });

    it("leaves the group and returns to the list", async () => {
        const user = userEvent.setup();
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        await user.click(screen.getByRole("button", { name: "Participants" }));
        await user.click(screen.getByRole("button", { name: "Leave group" }));
        await user.click(confirmButton("Leave group"));

        await waitFor(() => {
            expect(fake.callsFor("POST", "conv_g/leave")).toHaveLength(1);
        });
        expect(screen.queryByRole("textbox", { name: "Internal message" })).toBeNull();
    });

    it("shows a new message from the feed in the open conversation and updates the list", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        const groupMessages = [...GROUP_MESSAGES];
        server({ stream, groupMessages });
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        groupMessages.push(
            message({
                id: "msg_g3",
                conversation_id: "conv_g",
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: "Count me in",
                created_at: NOW + 20,
            }),
        );

        await act(async () => {
            controller?.enqueue(
                encoder.encode(
                    `id: 9\nevent: message.created\ndata: ${JSON.stringify({
                        channel: "internal",
                        conversation_id: "conv_g",
                        message_id: "msg_g3",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                    })}\n\n`,
                ),
            );
        });

        expect(await threadText("Count me in")).toBeInTheDocument();
    });

    it("counts an unread message of a conversation that is not open", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        server({ stream });
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        await act(async () => {
            controller?.enqueue(
                encoder.encode(
                    `id: 10\nevent: message.created\ndata: ${JSON.stringify({
                        channel: "internal",
                        conversation_id: "conv_d",
                        message_id: "msg_3",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                    })}\n\n`,
                ),
            );
        });

        expect(await screen.findByText("New message")).toBeInTheDocument();
        const row = document.querySelector<HTMLElement>('[data-conversation-id="conv_d"]');
        expect(row).not.toBeNull();
        expect(within(row!).getByText("1")).toBeInTheDocument();
    });

    it("does not show client, channel, AI or assignment actions", async () => {
        server();
        build("/orgs/org_1/inbox/internal/conv_g");

        await threadText("Hello team");
        expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Assign" })).toBeNull();
        expect(screen.queryByText(/WhatsApp/i)).toBeNull();
        expect(screen.queryByText(/AI/i)).toBeNull();
    });

    it("shows the denied state when the actor has no access", async () => {
        server({ listStatus: 403 });
        build();

        expect(
            await screen.findByText("You do not have access to this department"),
        ).toBeInTheDocument();
    });
});
