import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InternalChat } from "./InternalChat";
import { InboxWorkspace, InboxWorkspaceEmpty } from "./InboxWorkspace";
import { InternalInboxProvider } from "../../components/inbox/internalInbox";
import { resetDrafts } from "../../components/inbox/useDrafts";
import { FakeServer, type Call } from "../../testing/server";
import { setToken } from "../../api/client";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
import { audioSession } from "../../media/audioSession";
import type { InternalConversation, InternalMessage } from "../../api/internalChat";

const sessionState = vi.hoisted(() => ({ canWrite: true }));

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
                id: "me",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: sessionState.canWrite,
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

const BASELINE_PAGE = {
    items: [
        { ...DIRECT, unread: 2, event_seq: 100 },
        { ...GROUP, unread: 0, event_seq: 100 },
    ],
    next_cursor: null,
};

const NAMED_GROUP: InternalConversation = {
    ...GROUP,
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1, display_name: "Leo Mendes" },
        { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
    ],
    last_message: {
        id: "msg_g2",
        author_id: "user:bia",
        author_name: "Bia Costa",
        text: "Hello team",
        created_at: NOW + 3,
    },
};

const CARLOS: InternalConversation = {
    id: "conv_c",
    org_id: "org_1",
    channel: "internal",
    title: null,
    type: "direct",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:carlos", role: "member", added_at: NOW + 1 },
    ],
    created_at: NOW,
    updated_at: NOW + 3,
    last_message_at: null,
};

const NAMED_MEMBERS = {
    items: [
        {
            department_id: "dep_1",
            actor_ids: ["user:me", "user:leo", "user:bia", "user:carlos"],
            actors: [
                { actor_id: "user:carlos", display_name: "Carlos Moreira" },
                { actor_id: "user:bia", display_name: "Bia From Members" },
            ],
        },
    ],
    next_cursor: null,
};

const NAMED_PAGE = { items: [CARLOS, NAMED_GROUP], next_cursor: null };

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
    directMessagesFor?: (call: Call) => { items: InternalMessage[]; next_cursor: string | null };
    groupMessages?: InternalMessage[];
    stream?: ReadableStream<Uint8Array>;
    listStatus?: number;
    members?: unknown;
    sentMessage?: (body: unknown) => InternalMessage;
} = {}) {
    const direct = options.directMessages ?? DIRECT_MESSAGES;
    const group = options.groupMessages ?? GROUP_MESSAGES;
    const fake = new FakeServer()
        .respond("GET", "conv_d/messages", (call) => ({
            status: 200,
            body:
                options.directMessagesFor !== undefined
                    ? options.directMessagesFor(call)
                    : { items: direct, next_cursor: null },
        }))
        .respond("GET", "conv_g/messages", { status: 200, body: { items: group, next_cursor: null } })
        .respond("POST", "/messages", (call) => {
            if (options.sentMessage !== undefined) {
                return { status: 201, body: options.sentMessage(call.body) };
            }
            return {
                status: 201,
                body: message({
                    id: "msg_sent",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: String((call.body as { text?: string }).text ?? ""),
                    created_at: NOW + 10,
                }),
            };
        })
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
        .respond("GET", "/members", { status: 200, body: options.members ?? MEMBERS })
        .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/events", { status: 200, stream: options.stream ?? heldStream() })
        .respond("GET", "/active-contact/targets", { status: 200, body: { sections: [] } })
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

function build(path = "/orgs/org_1/inbox/internal", state?: unknown) {
    return render(
        <MemoryRouter
            initialEntries={[state === undefined ? path : { pathname: path, state }]}
        >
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
    sessionState.canWrite = true;
    resetDrafts();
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
    vi.useRealTimers();
    vi.unstubAllGlobals();
    setToken(null);
});

function rowOf(conversationId: string): HTMLElement {
    const row = document.querySelector<HTMLElement>(
        `[data-conversation-id="${conversationId}"]`,
    );
    if (row === null) throw new Error(`row ${conversationId} not rendered`);
    return row;
}

function messageFrame(
    id: number,
    conversationId: string,
    messageId: string,
    authorId = "user:leo",
    authorName = "Leo Mendes",
): Uint8Array {
    const payload = {
        conversation_id: conversationId,
        channel: "internal",
        message_id: messageId,
        author_id: authorId,
        author_name: authorName,
        participants: ["user:me", "user:leo"],
    };
    return encoder.encode(
        `id: ${id}\nevent: message.created\ndata: ${JSON.stringify({
            seq: id,
            org_id: "org_1",
            conversation_id: conversationId,
            kind: "message.created",
            payload,
            created_at: NOW + id,
        })}\n\n`,
    );
}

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

    it("focuses the composer when opened with the focus request", async () => {
        server();
        build("/orgs/org_1/inbox/internal/conv_d", { focusComposer: true });

        await threadText("Can you cover the 16h shift?");
        const field = screen.getByRole("textbox", { name: "Internal message" });
        await waitFor(() => expect(field).toHaveFocus());
    });

    it("does not focus the composer without the focus request", async () => {
        server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        const field = screen.getByRole("textbox", { name: "Internal message" });
        expect(field).not.toHaveFocus();
    });

    it("marks the conversation as read up to the last message when the history loads", async () => {
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Yes, I can.");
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

    it("seeds the unread badges from the server list", async () => {
        server({ page: BASELINE_PAGE });
        build();

        await screen.findByText("Reception shift");
        expect(within(rowOf("conv_d")).getByText("2")).toBeInTheDocument();
        expect(within(rowOf("conv_g")).queryByText("New message")).toBeNull();
        expect(
            within(screen.getByRole("tab", { name: /^Unread/ })).getByText("1"),
        ).toBeInTheDocument();
    });

    it("ignores the replayed events up to the list baseline", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        const fake = server({ page: BASELINE_PAGE, stream });
        build();

        await screen.findByText("Reception shift");
        vi.useFakeTimers();
        await act(async () => {
            controller?.enqueue(messageFrame(40, "conv_d", "msg_replay_1"));
            controller?.enqueue(messageFrame(100, "conv_d", "msg_replay_2"));
        });
        await act(async () => {
            vi.advanceTimersByTime(1_500);
        });

        expect(fake.callsFor("GET", "/internal-conversations?limit=200")).toHaveLength(1);
        expect(within(rowOf("conv_d")).getByText("2")).toBeInTheDocument();
        expect(within(rowOf("conv_d")).queryByText("New message")).toBeNull();
    });

    it("debounces the list refetch and counts a live payload burst after the baseline", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        const fake = server({ page: BASELINE_PAGE, stream });
        build();

        await screen.findByText("Reception shift");
        vi.useFakeTimers();
        await act(async () => {
            controller?.enqueue(messageFrame(101, "conv_d", "msg_live_1"));
            controller?.enqueue(messageFrame(102, "conv_d", "msg_live_2"));
            controller?.enqueue(messageFrame(103, "conv_d", "msg_live_3"));
            controller?.enqueue(messageFrame(104, "conv_d", "msg_live_4"));
            controller?.enqueue(messageFrame(105, "conv_d", "msg_live_5"));
        });

        await act(async () => {
            vi.advanceTimersByTime(499);
        });
        expect(fake.callsFor("GET", "/internal-conversations?limit=200")).toHaveLength(1);
        expect(within(rowOf("conv_d")).getByText("7")).toBeInTheDocument();
        expect(within(rowOf("conv_d")).getByText("New message")).toBeInTheDocument();

        await act(async () => {
            vi.advanceTimersByTime(1);
        });
        expect(fake.callsFor("GET", "/internal-conversations?limit=200")).toHaveLength(2);
        await act(async () => {
            vi.advanceTimersByTime(2_000);
        });
        expect(fake.callsFor("GET", "/internal-conversations?limit=200")).toHaveLength(2);
        expect(within(rowOf("conv_d")).getByText("7")).toBeInTheDocument();
    });

    it("drops the unread badge when the conversation is opened", async () => {
        const user = userEvent.setup();
        server({ page: BASELINE_PAGE });
        build();

        await screen.findByText("Reception shift");
        expect(within(rowOf("conv_d")).getByText("2")).toBeInTheDocument();
        await user.click(rowOf("conv_d").querySelector("a")!);

        await waitFor(() => {
            expect(
                within(screen.getByRole("tab", { name: /^Unread/ })).getByText("0"),
            ).toBeInTheDocument();
        });
        expect(within(rowOf("conv_d")).queryByText("2")).toBeNull();
    });

    it("uses the server names in the row title, the drawer and the candidates", async () => {
        const user = userEvent.setup();
        server({ page: NAMED_PAGE, members: NAMED_MEMBERS });
        build("/orgs/org_1/inbox/internal/conv_g");

        expect(await screen.findByText("Carlos Moreira")).toBeInTheDocument();
        await threadText("Hello team");
        await user.click(screen.getByRole("button", { name: "Participants" }));

        const participants = within(drawer());
        expect(participants.getByText("Leo Mendes")).toBeInTheDocument();
        expect(participants.getByText("Bia Costa")).toBeInTheDocument();
        expect(participants.getByText("Marina Souza")).toBeInTheDocument();
        expect(participants.queryByText("me")).toBeNull();
        expect(participants.queryByText("bia")).toBeNull();
    });

    it("uses the member names in the new-conversation picker", async () => {
        const user = userEvent.setup();
        server({ page: NAMED_PAGE, members: NAMED_MEMBERS });
        build();

        await screen.findByText("Carlos Moreira");
        await user.click(screen.getByRole("button", { name: "New conversation" }));
        const dialog = await screen.findByRole("dialog", { name: "New conversation" });
        await user.click(within(dialog).getByRole("combobox", { name: "With whom" }));

        expect(
            await within(dialog).findByRole("option", { name: /Carlos Moreira/ }),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("option", { name: /Bia From Members/ }),
        ).toBeInTheDocument();
        expect(within(dialog).queryByRole("option", { name: /carlos/ })).toBeNull();
        expect(within(dialog).queryByRole("option", { name: /user:bia/ })).toBeNull();
    }, 15000);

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

describe("internal chat avatars", () => {
    it("never requests avatar pictures for internal conversations", async () => {
        const fake = server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        expect(fake.calls.some((call) => call.url.includes("/avatar"))).toBe(false);
        expect(document.querySelector(".poph-internal-conv .sofa-avatar__image")).toBeNull();
        expect(document.querySelector(".poph-internal-conv .sofa-avatar img")).toBeNull();
        expect(document.querySelector(".poph-conv-item__avatar img")).toBeNull();
    });
});

describe("internal chat files", () => {
    class FakeUploadXHR {
        static instances: FakeUploadXHR[] = [];
        static responseBody: unknown = null;
        method = "";
        url = "";
        headers: Record<string, string> = {};
        body: unknown = null;
        status = 0;
        responseText = "";
        upload: { onprogress: ((event: ProgressEvent) => void) | null } = { onprogress: null };
        onload: (() => void) | null = null;
        onerror: (() => void) | null = null;
        onabort: (() => void) | null = null;
        ontimeout: (() => void) | null = null;

        constructor() {
            FakeUploadXHR.instances.push(this);
        }

        open(method: string, url: string): void {
            this.method = method;
            this.url = url;
        }

        setRequestHeader(name: string, value: string): void {
            this.headers[name.toLowerCase()] = value;
        }

        send(body: unknown): void {
            this.body = body;
            queueMicrotask(() => {
                this.status = 201;
                this.responseText = JSON.stringify(FakeUploadXHR.responseBody);
                this.onload?.();
            });
        }

        abort(): void {
            this.onabort?.();
        }
    }

    it("sends a file from the internal composer and shows the bubble", async () => {
        const user = userEvent.setup({ applyAccept: false });
        setToken("poph_test_token");
        FakeUploadXHR.instances = [];
        FakeUploadXHR.responseBody = message({
            id: "msg_file",
            conversation_id: "conv_d",
            author_id: "user:me",
            author_name: "Marina Souza",
            text: "Caption for team",
            attachments: [
                {
                    id: "att_1",
                    name: "sheet.pdf",
                    mime: "application/pdf",
                    size_bytes: 7,
                    url: null,
                },
            ],
            created_at: NOW + 30,
        });
        vi.stubGlobal("XMLHttpRequest", FakeUploadXHR);
        const createObjectURL = vi.fn(() => "blob:internal-1");
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: createObjectURL,
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(),
        });
        const fake = server();
        fake.respond("GET", "/conversations/conv_d/attachments/att_1", {
            status: 200,
            text: "pdf-bytes",
            headers: { "content-type": "application/pdf" },
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        const field = screen.getByRole("textbox", { name: "Internal message" });
        await user.type(field, "Caption for team");
        const input = document.querySelector(
            '.poph-internal-conv input[type="file"]',
        ) as HTMLInputElement;
        expect(input).not.toBeNull();
        expect(input.accept).toContain("application/pdf");
        await user.upload(input, new File(["content"], "sheet.pdf", { type: "application/pdf" }));
        expect(screen.getByText("sheet.pdf")).toBeInTheDocument();
        const send = screen.getByRole("button", { name: "Send" });
        await waitFor(() => expect(send).toBeEnabled());
        await user.click(send);

        await waitFor(() => expect(FakeUploadXHR.instances).toHaveLength(1));
        const xhr = FakeUploadXHR.instances[0];
        expect(xhr?.method).toBe("POST");
        expect(xhr?.url).toBe("/admin/v1/orgs/org_1/internal-conversations/conv_d/files");
        expect(xhr?.headers["authorization"]).toBe("Bearer poph_test_token");
        const form = xhr?.body as FormData;
        expect(form.get("client_message_id")).not.toBe("");
        expect(form.get("caption")).toBe("Caption for team");
        expect((form.get("file") as File).name).toBe("sheet.pdf");

        await waitFor(() => {
            expect(thread().getByText("Caption for team")).toBeInTheDocument();
        });
        expect(thread().getByText("sheet.pdf")).toBeInTheDocument();
        await waitFor(() => expect(field).toHaveValue(""));
    });

    it("does not let a read-only viewer attach files", async () => {
        sessionState.canWrite = false;
        server();
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        const attach = screen.getByRole("button", {
            name: "Your profile reads the internal conversations, without sending messages.",
        });
        expect(attach).toBeDisabled();
        expect(document.querySelector('.poph-internal-conv input[type="file"]')).toBeNull();
    });
});

describe("internal chat audio updates", () => {
    it("updates the audio message from message.updated while playing and keeps the scroll", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        const audioMessage = message({
            id: "msg_audio",
            conversation_id: "conv_d",
            author_id: "user:leo",
            author_name: "Leo Mendes",
            text: "",
            created_at: NOW + 1,
            attachments: [
                {
                    id: "att_audio",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "ready",
                    kind: "audio",
                    duration_ms: 42000,
                    transcription_status: "pending",
                    transcription_text: null,
                },
            ],
        });
        const direct: InternalMessage[] = [audioMessage];
        const fake = server({ stream, directMessages: direct });
        fake.respond("GET", "/conversations/conv_d/attachments/att_audio", {
            status: 200,
            text: "audio-bytes",
            headers: { "content-type": "audio/ogg" },
        });
        let objectUrlSequence = 0;
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(() => `blob:internal-audio-${++objectUrlSequence}`),
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(),
        });
        vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("maybe");
        let playCalls = 0;
        let pauseCalls = 0;
        vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function play(
            this: HTMLAudioElement,
        ) {
            playCalls += 1;
            this.dispatchEvent(new Event("play"));
            return Promise.resolve();
        });
        vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function pause() {
            pauseCalls += 1;
        });
        const user = userEvent.setup();
        const view = build("/orgs/org_1/inbox/internal/conv_d");

        await waitFor(() =>
            expect(document.querySelector(".poph-internal-conv")).not.toBeNull(),
        );
        await user.click(await screen.findByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        const audio = view.container.querySelector("audio");
        expect(audio).not.toBeNull();
        const scroller = view.container.querySelector(".poph-conv-scroll") as HTMLElement;
        scroller.scrollTop = 42;

        direct[0] = {
            ...audioMessage,
            attachments: [
                {
                    ...audioMessage.attachments![0]!,
                    transcription_status: "ok",
                    transcription_text: "Internal live transcription",
                },
            ],
        };
        await act(async () => {
            controller?.enqueue(
                encoder.encode(
                    `id: 101\nevent: message.updated\ndata: ${JSON.stringify({
                        conversation_id: "conv_d",
                        message_id: "msg_audio",
                    })}\n\n`,
                ),
            );
        });

        expect(await screen.findByText("Internal live transcription")).toBeInTheDocument();
        expect(view.container.querySelector("audio")).toBe(audio);
        expect(screen.getByText("Playing")).toBeInTheDocument();
        expect(playCalls).toBe(1);
        expect(pauseCalls).toBe(0);
        expect(scroller.scrollTop).toBe(42);
        expect(fake.callsFor("GET", "/attachments/att_audio")).toHaveLength(1);
    }, 15_000);
});

describe("internal chat audio conversation switch", () => {
    it("stops the audio when switching to another conversation", async () => {
        setToken("poph_test_token");
        const audioMessage = message({
            id: "msg_audio_switch",
            conversation_id: "conv_d",
            author_id: "user:leo",
            author_name: "Leo Mendes",
            text: "",
            created_at: NOW + 1,
            attachments: [
                {
                    id: "att_audio_switch",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "ready",
                    kind: "audio",
                    duration_ms: 42000,
                    transcription_status: "ok",
                    transcription_text: "Switch test audio",
                },
            ],
        });
        const fake = server({ directMessages: [audioMessage] });
        fake.respond("GET", "/conversations/conv_d/attachments/att_audio_switch", {
            status: 200,
            text: "audio-bytes",
            headers: { "content-type": "audio/ogg" },
        });
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(() => "blob:internal-switch"),
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(),
        });
        vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("maybe");
        vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function play(
            this: HTMLAudioElement,
        ) {
            this.dispatchEvent(new Event("play"));
            return Promise.resolve();
        });
        let pauseCalls = 0;
        vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function pause() {
            pauseCalls += 1;
        });
        const user = userEvent.setup();
        build("/orgs/org_1/inbox/internal/conv_d");

        await waitFor(() =>
            expect(document.querySelector(".poph-internal-conv")).not.toBeNull(),
        );
        await user.click(await screen.findByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        expect(audioSession.activeId()).not.toBeNull();

        await user.click(within(rowOf("conv_g")).getByRole("link"));
        await waitFor(() => expect(audioSession.activeId()).toBeNull());
        expect(pauseCalls).toBeGreaterThan(0);
        clearAttachmentSources();
    }, 15_000);
});

describe("internal chat replies", () => {
    const replyFixture = {
        message_id: "msg_1",
        state: "linked",
        author: {
            kind: "member",
            id: "user:leo",
            name: "Leo Mendes",
            participant_number: null,
        },
        kind: "text",
        text: "Can you cover the 16h shift?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
    };

    const colleagueMessage = message({
        id: "msg_1",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Can you cover the 16h shift?",
        can_reply: true,
    });

    const ownMessage = message({
        id: "msg_2",
        author_id: "user:me",
        author_name: "Marina Souza",
        text: "Yes, I can.",
        created_at: NOW + 2,
        can_reply: true,
        reply: replyFixture,
    });

    async function chooseReply(messageId: string): Promise<void> {
        const row = document.querySelector(
            `[data-message-id="${messageId}"]`,
        ) as HTMLElement | null;
        if (row === null) throw new Error("internal message not rendered");
        await userEvent.setup().click(
            within(row).getByRole("button", { name: "More message actions" }),
        );
        await userEvent.setup().click(
            await screen.findByRole("menuitem", { name: "Reply" }),
        );
    }

    it("shows the quote, offers Reply and Copy text without reacting and sends the citation", async () => {
        const user = userEvent.setup();
        const fake = server({
            directMessages: [colleagueMessage, ownMessage],
            sentMessage: (body) =>
                message({
                    id: "msg_sent",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: String((body as { text?: string }).text ?? ""),
                    created_at: NOW + 10,
                    can_reply: true,
                    reply: replyFixture,
                }),
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Yes, I can.");
        expect(document.querySelector(".poph-reply-quote")).not.toBeNull();
        expect(document.querySelector(".poph-reaction-trigger")).toBeNull();

        const row = document.querySelector(
            '[data-message-id="msg_1"]',
        ) as HTMLElement | null;
        if (row === null) throw new Error("internal message not rendered");
        await user.click(
            within(row).getByRole("button", { name: "More message actions" }),
        );
        const menu = await screen.findByRole("menu");
        expect(within(menu).getByRole("menuitem", { name: "Reply" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Copy text" })).toBeInTheDocument();
        expect(within(menu).queryByRole("menuitem", { name: "React" })).toBeNull();
        await user.click(within(menu).getByRole("menuitem", { name: "Reply" }));

        expect(
            screen.getByRole("group", { name: "Replying to Leo Mendes" }),
        ).toBeInTheDocument();
        const field = screen.getByRole("textbox", { name: "Internal message" });
        await waitFor(() => expect(field).toHaveFocus());
        await user.type(field, "On my way");
        await user.click(screen.getByRole("button", { name: "Send" }));

        await waitFor(() =>
            expect(fake.callsFor("POST", "conv_d/messages")).toHaveLength(1),
        );
        expect(fake.callsFor("POST", "conv_d/messages")[0]?.body).toEqual({
            text: "On my way",
            reply_to_message_id: "msg_1",
        });
        expect(await threadText("On my way")).toBeInTheDocument();
        expect(
            screen.queryByRole("group", { name: "Replying to Leo Mendes" }),
        ).toBeNull();
        expect(field).toHaveValue("");
    });

    it("offers only Copy text for a read-only internal message", async () => {
        sessionState.canWrite = false;
        server({
            directMessages: [
                message({
                    id: "msg_1",
                    author_id: "user:leo",
                    author_name: "Leo Mendes",
                    text: "Can you cover the 16h shift?",
                    can_reply: false,
                }),
            ],
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        const row = document.querySelector(
            '[data-message-id="msg_1"]',
        ) as HTMLElement | null;
        if (row === null) throw new Error("internal message not rendered");
        await userEvent
            .setup()
            .click(within(row).getByRole("button", { name: "More message actions" }));
        const menu = await screen.findByRole("menu");
        expect(within(menu).getByRole("menuitem", { name: "Copy text" })).toBeInTheDocument();
        expect(within(menu).queryByRole("menuitem", { name: "Reply" })).toBeNull();
        expect(within(menu).queryByRole("menuitem", { name: "React" })).toBeNull();
        expect(document.querySelector(".poph-reaction-trigger")).toBeNull();
    });

    it("uses Alt+R for the focused message or the last received one from the field", async () => {
        server({ directMessages: [colleagueMessage, ownMessage] });
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Yes, I can.");
        const field = screen.getByRole("textbox", { name: "Internal message" });
        field.focus();
        fireEvent.keyDown(field, { key: "r", code: "KeyR", altKey: true });

        expect(
            screen.getByRole("group", { name: "Replying to Leo Mendes" }),
        ).toBeInTheDocument();
        expect(
            within(screen.getByRole("group", { name: "Replying to Leo Mendes" })).getByText(
                "Can you cover the 16h shift?",
                { exact: false },
            ),
        ).toBeInTheDocument();

        await userEvent
            .setup()
            .click(screen.getByRole("button", { name: "Cancel reply" }));
        const ownRow = document.querySelector(
            '[data-message-id="msg_2"]',
        ) as HTMLElement | null;
        if (ownRow === null) throw new Error("own message not rendered");
        ownRow.focus();
        fireEvent.keyDown(ownRow, { key: "r", code: "KeyR", altKey: true });
        expect(
            screen.getByRole("group", { name: "Replying to You" }),
        ).toBeInTheDocument();
    });

    it("sends the citation on the internal file route and shows the quote", async () => {
        class FakeUploadXHR {
            static instances: FakeUploadXHR[] = [];
            static responseBody: unknown = null;
            method = "";
            url = "";
            headers: Record<string, string> = {};
            body: unknown = null;
            status = 0;
            responseText = "";
            upload: { onprogress: ((event: ProgressEvent) => void) | null } = {
                onprogress: null,
            };
            onload: (() => void) | null = null;
            onerror: (() => void) | null = null;
            onabort: (() => void) | null = null;
            ontimeout: (() => void) | null = null;

            constructor() {
                FakeUploadXHR.instances.push(this);
            }

            open(method: string, url: string): void {
                this.method = method;
                this.url = url;
            }

            setRequestHeader(name: string, value: string): void {
                this.headers[name.toLowerCase()] = value;
            }

            send(body: unknown): void {
                this.body = body;
                queueMicrotask(() => {
                    this.status = 201;
                    this.responseText = JSON.stringify(FakeUploadXHR.responseBody);
                    this.onload?.();
                });
            }

            abort(): void {
                this.onabort?.();
            }
        }
        const user = userEvent.setup({ applyAccept: false });
        setToken("poph_test_token");
        FakeUploadXHR.instances = [];
        FakeUploadXHR.responseBody = message({
            id: "msg_file",
            conversation_id: "conv_d",
            author_id: "user:me",
            author_name: "Marina Souza",
            text: "Caption for team",
            attachments: [
                {
                    id: "att_1",
                    name: "sheet.pdf",
                    mime: "application/pdf",
                    size_bytes: 7,
                    url: null,
                },
            ],
            created_at: NOW + 30,
            can_reply: true,
            reply: replyFixture,
        });
        vi.stubGlobal("XMLHttpRequest", FakeUploadXHR);
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(() => "blob:internal-reply"),
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: vi.fn(),
        });
        const fake = server({ directMessages: [colleagueMessage] });
        fake.respond("GET", "/conversations/conv_d/attachments/att_1", {
            status: 200,
            text: "pdf-bytes",
            headers: { "content-type": "application/pdf" },
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        await threadText("Can you cover the 16h shift?");
        await chooseReply("msg_1");
        const field = screen.getByRole("textbox", { name: "Internal message" });
        await user.type(field, "Caption for team");
        const input = document.querySelector(
            '.poph-internal-conv input[type="file"]',
        ) as HTMLInputElement | null;
        if (input === null) throw new Error("internal file input not rendered");
        await user.upload(
            input,
            new File(["content"], "sheet.pdf", { type: "application/pdf" }),
        );
        const send = screen.getByRole("button", { name: "Send" });
        await waitFor(() => expect(send).toBeEnabled());
        await user.click(send);

        await waitFor(() => expect(FakeUploadXHR.instances).toHaveLength(1));
        const form = FakeUploadXHR.instances[0]?.body as FormData;
        expect(form.get("reply_to_message_id")).toBe("msg_1");
        expect(form.get("caption")).toBe("Caption for team");
        expect((form.get("file") as File).name).toBe("sheet.pdf");
        expect(await threadText("Caption for team")).toBeInTheDocument();
        expect(
            screen.queryByRole("group", { name: "Replying to Leo Mendes" }),
        ).toBeNull();
        await waitFor(() => expect(field).toHaveValue(""));
    });
});

describe("internal chat history loading", () => {
    it("loads every page of a conversation with 201 messages", async () => {
        const many = Array.from({ length: 201 }, (_, index) =>
            message({
                id: `msg_${String(index + 1).padStart(3, "0")}`,
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: `Message ${index + 1}`,
                created_at: NOW + index,
            }),
        );
        const fake = server({
            directMessagesFor: (call) => {
                const cursor = new URL(call.url, "http://localhost").searchParams.get(
                    "cursor",
                );
                const start =
                    cursor === null
                        ? 0
                        : many.findIndex((item) => item.id === cursor) + 1;
                const items = many.slice(start, start + 200);
                return {
                    items,
                    next_cursor:
                        items.length === 200
                            ? (items[items.length - 1]?.id ?? null)
                            : null,
                };
            },
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        expect(await threadText("Message 201")).toBeInTheDocument();
        expect(fake.callsFor("GET", "conv_d/messages")).toHaveLength(2);
        await waitFor(() =>
            expect(
                fake.callsFor("POST", "conv_d/read")[0]?.body,
            ).toEqual({ last_read_message_id: "msg_201" }),
        );
    });

    it("stops at 2000 messages and keeps the next page for later", async () => {
        const many = Array.from({ length: 2001 }, (_, index) =>
            message({
                id: `msg_${String(index + 1).padStart(4, "0")}`,
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: `Message ${index + 1}`,
                created_at: NOW + index,
            }),
        );
        const fake = server({
            directMessagesFor: (call) => {
                const cursor = new URL(call.url, "http://localhost").searchParams.get(
                    "cursor",
                );
                const start =
                    cursor === null
                        ? 0
                        : many.findIndex((item) => item.id === cursor) + 1;
                const items = many.slice(start, start + 200);
                return {
                    items,
                    next_cursor:
                        items.length === 200
                            ? (items[items.length - 1]?.id ?? null)
                            : null,
                };
            },
        });
        build("/orgs/org_1/inbox/internal/conv_d");

        await waitFor(
            () =>
                expect(
                    document.querySelectorAll(".poph-internal-conv .poph-conv-msg")
                        .length,
                ).toBe(2000),
            { timeout: 20000 },
        );
        expect(fake.callsFor("GET", "conv_d/messages")).toHaveLength(10);
        expect(await threadText("Message 2000")).toBeInTheDocument();
        expect(await threadText("Message 1")).toBeInTheDocument();
        expect(document.querySelector('[data-message-id="msg_2001"]')).toBeNull();
    }, 30000);

    it("keeps a message that arrives while the history pages are loading", async () => {
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
            },
        });
        const direct = Array.from({ length: 200 }, (_, index) =>
            message({
                id: `msg_${String(index + 1).padStart(3, "0")}`,
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: `Message ${index + 1}`,
                created_at: NOW + index,
            }),
        );
        const fake = server({
            stream,
            directMessagesFor: (call) => {
                const cursor = new URL(call.url, "http://localhost").searchParams.get(
                    "cursor",
                );
                const start =
                    cursor === null
                        ? 0
                        : direct.findIndex((item) => item.id === cursor) + 1;
                const items = direct.slice(start, start + 200);
                return {
                    items,
                    next_cursor:
                        items.length === 200
                            ? (items[items.length - 1]?.id ?? null)
                            : null,
                };
            },
        });
        const installedFetch = globalThis.fetch;
        let releasePage: (() => void) | null = null;
        let held = false;
        vi.stubGlobal(
            "fetch",
            vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                const method = (init?.method ?? "GET").toUpperCase();
                if (
                    !held &&
                    method === "GET" &&
                    url.includes("conv_d/messages") &&
                    url.includes("cursor=msg_200")
                ) {
                    held = true;
                    const captured = installedFetch(input, init);
                    return new Promise<Response>((resolve) => {
                        releasePage = () => {
                            void captured.then((response) => resolve(response));
                        };
                    });
                }
                return installedFetch(input, init);
            }),
        );
        build("/orgs/org_1/inbox/internal/conv_d");

        await waitFor(() =>
            expect(document.querySelector(".poph-internal-conv")).not.toBeNull(),
        );
        await waitFor(() => expect(releasePage).not.toBeNull());
        direct.push(
            message({
                id: "msg_201",
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: "Arrived during load",
                created_at: NOW + 201,
            }),
        );
        await act(async () => {
            controller?.enqueue(messageFrame(9, "conv_d", "msg_201"));
        });
        await act(async () => {
            releasePage?.();
        });

        expect(await threadText("Message 1")).toBeInTheDocument();
        expect(await threadText("Arrived during load")).toBeInTheDocument();
        expect(fake.callsFor("GET", "conv_d/messages")).toHaveLength(3);
    });
});
