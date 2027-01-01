import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import { resetDrafts } from "../../components/inbox/useDrafts";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
import { clearPeopleCache } from "../../hooks/usePeople";
import { ConversationView } from "./ConversationView";
import { FakeServer, apiError, type Call } from "../../testing/server";

type FakeSession = {
    token: string;
    scope: string;
    orgs: Array<{ id: string; name: string; slug: string; status: string }>;
    kind: string;
    role: string | null;
    level: string;
    user: { id: string; email: string; display_name: string; organizations: unknown[] } | null;
};

let currentSession: FakeSession | null = null;
let currentCanWrite = true;

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: currentSession,
        canWrite: currentCanWrite,
        canAdmin: currentCanWrite,
    }),
}));

const ORG = "org_1";
const CONVERSATION = "conv_1";

const DEPARTMENTS = {
    items: [
        {
            id: "dep_1",
            org_id: ORG,
            name: "Reception",
            description: "",
            status: "active",
            created_at: 1,
            updated_at: 1,
            version: 1,
        },
    ],
};

const MEMBERS = {
    items: [{ department_id: "dep_1", actor_ids: ["actor_1", "user_2"] }],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown> = {}) {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "transferred",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: "Check-up values",
        target_department_id: "dep_1",
        assignee_id: "actor_1",
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_300_000,
        last_message_at: 1_700_000_300_000,
        unread: 0,
        last_read_message_id: null,
        ...overrides,
    };
}

function message(overrides: Record<string, unknown> = {}) {
    return {
        id: "msg_1",
        org_id: ORG,
        conversation_id: CONVERSATION,
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "What does the check-up cost?",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_060_000,
        ...overrides,
    };
}

const MESSAGES = [
    message(),
    message({
        id: "msg_2",
        direction: "out",
        role: "assistant",
        origin: "agent",
        author_name: "Bia",
        text: "The check-up includes an electrocardiogram.",
        created_at: 1_700_000_120_000,
    }),
    message({
        id: "msg_3",
        direction: "out",
        role: "assistant",
        origin: "human",
        author_name: "Marina Souza",
        text: "I can help with the appointment.",
        created_at: 1_700_000_300_000,
    }),
];

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

type ServerOptions = {
    conversation?: Record<string, unknown>;
    conversationProvider?: () => Record<string, unknown>;
    messages?: Array<Record<string, unknown>>;
    messagesFor?: (call: Call) => {
        items: Array<Record<string, unknown>>;
        next_cursor: string | null;
    };
    reactions?: (call: Call) => { status: number; body: unknown };
    turns?: Array<Record<string, unknown>>;
    people?: Array<{ actor_id: string; display_name: string }>;
    unread?: number;
    readStatus?: number;
    showStatus?: number;
    sendStatus?: number;
    sendErrorCode?: string;
    sendReply?: unknown;
    sendReopened?: boolean;
    sendConversation?: Record<string, unknown>;
    handbackStatus?: number;
    handbackCode?: string;
    events?: ReadableStream<Uint8Array>;
    avatar?: (call: Call) => {
        status: number;
        text?: string;
        headers?: Record<string, string>;
        body?: unknown;
    };
};

function install(options: ServerOptions = {}) {
    const server = new FakeServer();
    const members =
        options.people === undefined
            ? MEMBERS
            : {
                  items: [
                      {
                          department_id: "dep_1",
                          actor_ids: [
                              "actor_1",
                              "user_2",
                              ...options.people.map((person) => person.actor_id),
                          ],
                          actors: options.people,
                      },
                  ],
                  next_cursor: null,
              };
    server
        .respond("GET", `/conversations/${CONVERSATION}/turns`, {
            status: 200,
            body: { items: options.turns ?? [], next_cursor: null },
        })
        .respond("GET", `/conversations/${CONVERSATION}/messages`, (call) => ({
            status: 200,
            body:
                options.messagesFor !== undefined
                    ? options.messagesFor(call)
                    : { items: options.messages ?? MESSAGES, next_cursor: null },
        }))
        .respond("GET", `/conversations/${CONVERSATION}/reactions`, (call) =>
            options.reactions !== undefined
                ? options.reactions(call)
                : { status: 400, body: apiError(400, "validation", "no reactions").body },
        )
        .respond("POST", `/conversations/${CONVERSATION}/messages`, (call) => {
            if (options.sendStatus !== undefined) {
                return apiError(
                    options.sendStatus,
                    options.sendErrorCode ?? "conflict",
                    "the conversation changed",
                );
            }
            void call;
            return {
                status: 201,
                body: {
                    message: message({
                        id: "msg_9",
                        direction: "out",
                        role: "assistant",
                        origin: "human",
                        author_name: "Marina Souza",
                        text: "Good morning, Ana!",
                        created_at: 1_700_000_400_000,
                        ...(options.sendReply === undefined ? {} : { reply: options.sendReply }),
                    }),
                    outbox: {
                        id: "out_1",
                        turn_id: "turn_1",
                        kind: "text",
                        state: "pending",
                        created_at: 1_700_000_400_000,
                    },
                    conversation: options.sendConversation ?? conversation(),
                    transferred: false,
                    repeated: false,
                    ...(options.sendReopened === undefined
                        ? {}
                        : { reopened: options.sendReopened }),
                },
            };
        })
        .respond("POST", `/conversations/${CONVERSATION}/read`, {
            status: options.readStatus ?? 200,
            body: {
                conversation_id: CONVERSATION,
                actor_id: "actor_1",
                last_read_message_id: null,
                updated_at: 1,
            },
        })
        .respond("POST", `/conversations/${CONVERSATION}/takeover`, {
            status: 200,
            body: conversation({ status: "transferred", assignee_id: "actor_1" }),
        })
        .respond("POST", `/conversations/${CONVERSATION}/handback`, () => {
            if (options.handbackStatus !== undefined) {
                return apiError(
                    options.handbackStatus,
                    options.handbackCode ?? "conversation_without_assistant",
                    "handback refused",
                );
            }
            return {
                status: 200,
                body: conversation({ status: "open", assignee_id: null }),
            };
        })
        .respond("POST", `/conversations/${CONVERSATION}/assign`, {
            status: 200,
            body: conversation({ status: "transferred", assignee_id: "user_2" }),
        })
        .respond("POST", `/conversations/${CONVERSATION}/close`, {
            status: 200,
            body: conversation({ status: "closed", version: 4 }),
        })
        .respond("POST", `/conversations/${CONVERSATION}/reopen`, {
            status: 200,
            body: conversation({ status: "open", version: 5 }),
        })
        .respond("GET", `/conversations?limit=200&unread=true`, {
            status: 200,
            body: {
                items: [{ id: CONVERSATION, unread: options.unread ?? 1 }],
                next_cursor: null,
            },
        })
        .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
        .respond("GET", "/members", { status: 200, body: members })
        .respond("GET", "/assistant/threads?limit=50", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/events", { status: 200, stream: options.events ?? openStream() })
        .respond("GET", `/conversations/${CONVERSATION}/avatar`, (call) => {
            if (options.avatar !== undefined) return options.avatar(call);
            return { status: 404, body: { code: "avatar_unavailable", message: "no avatar" } };
        })
        .respond("GET", `/conversations/${CONVERSATION}`, () => {
            if (options.showStatus === 403) {
                return { status: 403, body: apiError(403, "forbidden", "no access").body };
            }
            return {
                status: options.showStatus ?? 200,
                body: options.conversationProvider
                    ? options.conversationProvider()
                    : (options.conversation ?? conversation()),
            };
        })
        .install();
    return server;
}

function LocationProbe() {
    const location = useLocation();
    return <output data-testid="location">{location.pathname}</output>;
}

function build(path = `/orgs/${ORG}/inbox/${CONVERSATION}`, state?: unknown) {
    return render(
        <MemoryRouter
            initialEntries={[state === undefined ? path : { pathname: path, state }]}
        >
            <Routes>
                <Route path="/orgs/:orgId/inbox/:conversationId" element={<ConversationView />} />
                <Route
                    path="/orgs/:orgId/inbox/internal/line/:conversationId"
                    element={<ConversationView />}
                />
                <Route path="/orgs/:orgId/inbox" element={<p>inbox</p>} />
            </Routes>
            <LocationProbe />
        </MemoryRouter>,
    );
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    currentCanWrite = true;
    window.localStorage.clear();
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
    clearAttachmentSources();
    clearPeopleCache();
    setToken("poph_test_token");
    currentSession = {
        token: "poph_teste",
        scope: "org",
        orgs: [{ id: ORG, name: "Aurora Clinic", slug: "aurora", status: "active" }],
        kind: "human",
        role: "manager",
        level: "write",
        user: {
            id: "actor_1",
            email: "marina@example.com",
            display_name: "Marina Souza",
            organizations: [],
        },
    };
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    clearAvatarCache();
    clearAttachmentSources();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function avatarBytes(call: Call) {
    const version = new URLSearchParams(call.url.split("?")[1] ?? "").get("v") ?? "v1";
    return {
        status: 200,
        text: `image-${version}`,
        headers: {
            "content-type": "image/png",
            "cache-control": "private, max-age=60",
            etag: `"${version}"`,
        },
    };
}

function detailCalls(server: FakeServer): number {
    return server.calls.filter(
        (call) =>
            call.method === "GET" &&
            call.url.endsWith(`/conversations/${CONVERSATION}`),
    ).length;
}

function messageCalls(server: FakeServer): number {
    return server.calls.filter(
        (call) =>
            call.method === "GET" &&
            call.url.includes(`/conversations/${CONVERSATION}/messages`),
    ).length;
}

describe("conversation view", () => {
    it("renders the history with author, origin and time", async () => {
        install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByText("WHATSAPP")).toBeInTheDocument();
        expect(screen.getByText("RECEPTION")).toBeInTheDocument();
        expect(screen.getByText("WhatsApp · +55 (11) 99999-0000")).toBeInTheDocument();
        expect(screen.queryByText(/5511999990000/)).toBeNull();

        expect(screen.getByText("What does the check-up cost?")).toBeInTheDocument();
        expect(screen.getByText("The check-up includes an electrocardiogram.")).toBeInTheDocument();
        expect(screen.getByText("I can help with the appointment.")).toBeInTheDocument();

        expect(screen.getByText("CLIENT")).toBeInTheDocument();
        expect(screen.getByText("AI ASSISTANT")).toBeInTheDocument();
        expect(screen.getByText("HUMAN ATTENDANT")).toBeInTheDocument();
        expect(screen.getByText("Bia")).toBeInTheDocument();
        expect(screen.getByText("Marina Souza")).toBeInTheDocument();
    });

    it("marks the conversation read up to the newest shown message when history loads", async () => {
        const server = install({
            unread: 1,
            conversation: conversation({ unread: 1, last_read_message_id: null }),
        });
        build();

        await screen.findByText("New messages · 1");
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/read`)).toHaveLength(1);
        });
        expect(
            server.callsFor("POST", `/conversations/${CONVERSATION}/read`)[0]?.body,
        ).toEqual({ last_read_message_id: "msg_3" });
        expect(
            server.callsFor("GET", "/conversations?limit=200&unread=true"),
        ).toHaveLength(0);
    });

    it("sends a message with a client message id and shows the reply", async () => {
        const user = userEvent.setup();
        const server = install();
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "Good morning, Ana!");
        await user.click(screen.getByRole("button", { name: "Send" }));

        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/messages`)).toHaveLength(1);
        });
        const [call] = server.callsFor("POST", `/conversations/${CONVERSATION}/messages`);
        expect(call?.body).toMatchObject({
            text: "Good morning, Ana!",
            attachment_ids: [],
            client_message_id: expect.stringMatching(/^cmsg_/),
        });
        expect(await screen.findByText("Good morning, Ana!")).toBeInTheDocument();
        expect(within(screen.getByText("Good morning, Ana!").closest("article") as HTMLElement).getByText("HUMAN ATTENDANT")).toBeInTheDocument();
    });

    it("keeps the draft and offers reload when send hits a version conflict", async () => {
        const user = userEvent.setup();
        const server = install({ sendStatus: 412 });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "Good morning, Ana!");
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(
            await screen.findByText("This conversation changed. Reload to continue."),
        ).toBeInTheDocument();
        expect(field).toHaveValue("Good morning, Ana!");
        expect(screen.getByText("Draft kept")).toBeInTheDocument();

        const [call] = server.callsFor("POST", `/conversations/${CONVERSATION}/messages`);
        expect(call?.headers["if-match"]).toBe("3");

        await user.click(screen.getByRole("button", { name: "Reload" }));
        await waitFor(() => {
            expect(
                screen.queryByText("This conversation changed. Reload to continue."),
            ).toBeNull();
        });
    });

    it("reopens a closed conversation by sending, applies the returned conversation and announces it", async () => {
        const user = userEvent.setup();
        const server = install({
            conversation: conversation({ status: "closed", version: 4 }),
            sendReopened: true,
        });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeEnabled();
        expect(field).toHaveAttribute("placeholder", "Closed conversation — write to reopen it");
        await user.clear(field);
        await user.type(field, "Back again");
        await user.click(screen.getByRole("button", { name: "Send and reopen" }));

        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/messages`)).toHaveLength(1);
        });
        expect(
            server.callsFor("POST", `/conversations/${CONVERSATION}/messages`)[0]?.body,
        ).toMatchObject({ text: "Back again" });

        const announcement = await screen.findByText(
            "Conversation reopened and assigned to you.",
        );
        expect(announcement.closest('[role="status"]')).not.toBeNull();

        await waitFor(() => {
            expect(screen.queryByRole("button", { name: "Send and reopen" })).toBeNull();
        });
        expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
        expect(field).toBeEnabled();
    });

    it("keeps the current error when sending to a closed conversation answers 409 conversation_closed", async () => {
        const user = userEvent.setup();
        const server = install({
            conversation: conversation({ status: "closed", version: 4 }),
            sendStatus: 409,
            sendErrorCode: "conversation_closed",
        });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        await user.clear(field);
        await user.type(field, "Back again");
        await user.click(screen.getByRole("button", { name: "Send and reopen" }));

        expect(
            await screen.findByText("This conversation changed. Reload to continue."),
        ).toBeInTheDocument();
        expect(field).toHaveValue("Back again");
        expect(screen.getByText("Draft kept")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send and reopen" })).toBeInTheDocument();
        expect(
            screen.queryByText("Conversation reopened and assigned to you."),
        ).toBeNull();
        expect(server.callsFor("POST", `/conversations/${CONVERSATION}/messages`)).toHaveLength(1);
    });

    it("takes over, hands back, assigns and closes", async () => {
        const user = userEvent.setup();
        const server = install({ conversation: conversation({ status: "open", assignee_id: null }) });
        build();

        await user.click(await screen.findByRole("button", { name: "Take over now" }));
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/takeover`)).toHaveLength(1);
        });

        const handbackButtons = await screen.findAllByRole("button", {
            name: "Hand back to AI",
        });
        await user.click(handbackButtons[0] as HTMLElement);
        const handbackDialog = await screen.findByRole("dialog");
        await user.click(
            within(handbackDialog).getByRole("button", { name: "Hand back to assistant" }),
        );
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/handback`)).toHaveLength(1);
        });

        await user.click(await screen.findByRole("button", { name: "More actions" }));
        await user.click(await screen.findByRole("menuitem", { name: "Assign" }));
        const assignDialog = await screen.findByRole("dialog");
        await screen.findByRole("option", { name: "user_2" });
        await user.selectOptions(within(assignDialog).getByLabelText("Responsible"), "user_2");
        await user.click(within(assignDialog).getByRole("button", { name: "Confirm" }));
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/assign`)).toHaveLength(1);
        });
        expect(server.callsFor("POST", `/conversations/${CONVERSATION}/assign`)[0]?.body).toEqual({
            actor_id: "user_2",
        });

        await user.click(await screen.findByRole("button", { name: "More actions" }));
        await user.click(await screen.findByRole("menuitem", { name: "Close" }));
        const closeDialog = await screen.findByRole("dialog");
        await user.click(within(closeDialog).getByRole("button", { name: "Close" }));
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/close`)).toHaveLength(1);
        });
        expect(
            server.callsFor("POST", `/conversations/${CONVERSATION}/close`)[0]?.headers["if-match"],
        ).toBe("3");
        expect(await screen.findByRole("button", { name: "Reopen" })).toBeInTheDocument();
    });

    it("hides transfer, assign and handback actions on a personal conversation", async () => {
        const user = userEvent.setup();
        install({
            conversation: conversation({
                personal: true,
                status: "open",
                assignee_id: "actor_1",
                agent_id: "agent_1",
                agent_name: "Bia",
                target_department_id: "dep_1",
            }),
        });
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("note", { name: "Personal conversation: only you see it" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        expect(screen.queryByText("Transfer")).toBeNull();
        expect(screen.queryByLabelText("Department")).toBeNull();
        expect(screen.queryByLabelText("Responsible")).toBeNull();

        await user.click(screen.getByRole("button", { name: "More actions" }));
        const menu = await screen.findByRole("menu", { name: "More actions" });
        expect(within(menu).queryByRole("menuitem", { name: "Hand back to assistant" })).toBeNull();
        expect(within(menu).queryByRole("menuitem", { name: "Assign" })).toBeNull();
        expect(within(menu).getByRole("menuitem", { name: "Mark as read" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Close" })).toBeInTheDocument();
    });

    it("focuses the composer when the conversation opens with the focus request", async () => {
        install();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`, { focusComposer: true });

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        await waitFor(() => expect(field).toHaveFocus());
    });

    it("does not focus the composer without the focus request", async () => {
        install();
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        expect(field).not.toHaveFocus();
    });

    it("keeps a viewer reading without any write action", async () => {
        currentCanWrite = false;
        currentSession = { ...(currentSession as FakeSession), role: "viewer", level: "read" };
        const server = install();
        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Take over conversation" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Hand back to assistant" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Assign" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeDisabled();
        expect(
            screen.getByText("You can read and mark as read, but you cannot reply."),
        ).toBeInTheDocument();

        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/read`)).toHaveLength(1);
        });
    });

    it("transfers the department and assigns from the details panel", async () => {
        const user = userEvent.setup();
        const server = install({
            conversation: conversation({ target_department_id: null, assignee_id: "actor_1" }),
        });
        build();

        const department = await screen.findByLabelText("Department");
        await user.selectOptions(department, "dep_1");
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/transfer`)).toHaveLength(1);
        });
        expect(server.callsFor("POST", `/conversations/${CONVERSATION}/transfer`)[0]?.body).toEqual({
            department_id: "dep_1",
            reason: "Department changed from the details panel",
        });

        const assignee = screen.getByLabelText("Responsible");
        await screen.findByRole("option", { name: "user_2" });
        await user.selectOptions(assignee, "user_2");
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/assign`)).toHaveLength(1);
        });
        expect(server.callsFor("POST", `/conversations/${CONVERSATION}/assign`)[0]?.body).toEqual({
            actor_id: "user_2",
        });
    });

    it("closes from the details panel after the confirmation", async () => {
        const user = userEvent.setup();
        const server = install();
        build();

        await user.click(await screen.findByRole("button", { name: "End conversation" }));
        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Close conversation")).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "Close" }));
        await waitFor(() => {
            expect(server.callsFor("POST", `/conversations/${CONVERSATION}/close`)).toHaveLength(1);
        });
    });

    it("switches to the assistant tab without losing the conversation", async () => {
        const user = userEvent.setup();
        install();
        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
        await user.click(screen.getByRole("tab", { name: "POP Bot" }));

        expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
        expect(screen.queryByText("HANDLING")).toBeNull();

        await user.click(screen.getByRole("tab", { name: "Details" }));
        expect(screen.getByText("HANDLING")).toBeInTheDocument();
    });

    it("shows the assistant reply in streaming while the turn runs", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        install({
            conversation: conversation({ status: "open", assignee_id: null }),
            events: stream,
        });
        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    `id: 90\nevent: turn.started\ndata: {"seq":90,"org_id":"org_1","conversation_id":"${CONVERSATION}","kind":"turn.started","payload":{"conversation_id":"${CONVERSATION}","turn_id":"turn_9","state":"running"},"created_at":${Date.now()}}\n\n`,
                ),
            );
        });

        expect(await screen.findByText("Replying")).toBeInTheDocument();
        expect(screen.getByText("▌")).toBeInTheDocument();
    });

    it("shows the denied state when the operator cannot see the department", async () => {
        install({ showStatus: 403 });
        build();

        expect(await screen.findByText("You do not have access to this department")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Back to Inbox" })).toBeInTheDocument();
    });

    it("updates contact and account photos in place from conversation.avatar events without refetching or moving scroll", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        const server = install({
            conversation: conversation({
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: "v1",
                account_avatar_version: "a1",
            }),
            messages: [
                ...MESSAGES,
                message({
                    id: "msg_4",
                    direction: "out",
                    role: "assistant",
                    origin: "device",
                    author_name: "Marina Souza",
                    text: "Sent from the phone",
                    created_at: 1_700_000_360_000,
                }),
            ],
            avatar: avatarBytes,
            events: stream,
        });
        const { container } = build();

        const header = () => container.querySelector(".poph-conv-head__avatar") as HTMLElement;
        const inHead = () =>
            container.querySelector(
                'li[data-message-id="msg_1"] .poph-conv-msg__avatar',
            ) as HTMLElement;
        const deviceHead = () =>
            container.querySelector(
                'li[data-message-id="msg_4"] .poph-conv-msg__avatar',
            ) as HTMLElement;

        await waitFor(() => {
            expect(header().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-1");
            expect(inHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-1");
            expect(deviceHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-2");
        });
        const detailBefore = detailCalls(server);
        const messagesBefore = messageCalls(server);
        expect(detailBefore).toBe(1);
        expect(messagesBefore).toBe(1);
        const scroller = container.querySelector(".poph-conv-scroll") as HTMLElement;
        scroller.scrollTop = 40;
        expect(scroller.scrollTop).toBe(40);

        const send = (frame: string) => {
            act(() => {
                streamController?.enqueue(encoder.encode(frame));
            });
        };

        send(
            'id: 10\nevent: conversation.avatar\ndata: {"seq":10,"conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"contact","version":"v2"}}\n\n',
        );
        await waitFor(() => {
            expect(header().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-3");
            expect(inHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-3");
        });
        expect(deviceHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-2");
        expect(detailCalls(server)).toBe(detailBefore);
        expect(messageCalls(server)).toBe(messagesBefore);
        expect(container.querySelector(".poph-conv-loading")).toBeNull();
        expect(scroller.scrollTop).toBe(40);

        send(
            'id: 11\nevent: conversation.avatar\ndata: {"seq":11,"conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"account","version":"a2"}}\n\n',
        );
        await waitFor(() => {
            expect(deviceHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-4");
        });
        expect(header().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-3");
        expect(detailCalls(server)).toBe(detailBefore);
        expect(messageCalls(server)).toBe(messagesBefore);
        expect(scroller.scrollTop).toBe(40);

        send(
            'id: 12\nevent: conversation.avatar\ndata: {"seq":12,"conversation_id":"conv_1","kind":"conversation.avatar","payload":{"kind":"contact","version":null}}\n\n',
        );
        await waitFor(() => {
            expect(header().querySelector("img")).toBeNull();
            expect(inHead().querySelector("img")).toBeNull();
        });
        expect(header().querySelector(".sofa-avatar__initials")).not.toBeNull();
        expect(inHead().querySelector(".sofa-avatar__initials")).not.toBeNull();
        expect(deviceHead().querySelector("img")?.getAttribute("src")).toBe("blob:avatar-4");
        expect(detailCalls(server)).toBe(detailBefore);
        expect(messageCalls(server)).toBe(messagesBefore);
        expect(scroller.scrollTop).toBe(40);
        expect(container.querySelector(".poph-conv-loading")).toBeNull();
    });

    it("shows the group picture in the header but never fetches photos for group messages", async () => {
        const server = install({
            conversation: conversation({
                integration_id: "int_1",
                external_peer: "120363000000000000@g.us",
                avatar_version: "group-v1",
                account_avatar_version: "account-v1",
            }),
            messages: [
                ...MESSAGES,
                message({
                    id: "msg_4",
                    direction: "out",
                    role: "assistant",
                    origin: "device",
                    author_name: "Marina Souza",
                    text: "Sent from the phone",
                    created_at: 1_700_000_360_000,
                }),
            ],
            avatar: avatarBytes,
        });
        const { container } = build();

        await waitFor(() => {
            expect(
                container.querySelector(".poph-conv-head__avatar img")?.getAttribute("src"),
            ).toBe("blob:avatar-1");
        });
        expect(container.querySelectorAll(".poph-conv-msg__avatar img")).toHaveLength(0);
        expect(
            container.querySelectorAll(".poph-conv-msg__avatar .sofa-avatar__initials").length,
        ).toBeGreaterThan(0);
        const calls = server.callsFor("GET", "/conversations/conv_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("kind=contact&v=group-v1");
        expect(calls.some((call) => call.url.includes("kind=account"))).toBe(false);
    });

    it("sends a WhatsApp file through the upload route and appends the bubble", async () => {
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
        const user = userEvent.setup();
        const server = install();
        server.respond("GET", `/conversations/${CONVERSATION}/attachments/att_file`, {
            status: 200,
            text: "pdf-bytes",
            headers: { "content-type": "application/pdf" },
        });
        vi.stubGlobal("XMLHttpRequest", FakeUploadXHR);
        FakeUploadXHR.instances = [];
        FakeUploadXHR.responseBody = {
            message: message({
                id: "msg_file",
                direction: "out",
                role: "assistant",
                origin: "human",
                author_name: "Marina Souza",
                text: "Caption one",
                attachments: [
                    {
                        id: "att_file",
                        name: "sheet.pdf",
                        mime: "application/pdf",
                        size_bytes: 7,
                        url: null,
                    },
                ],
                created_at: 1_700_000_500_000,
            }),
            outbox: {
                id: "out_2",
                turn_id: "turn_1",
                kind: "file",
                state: "pending",
                created_at: 1_700_000_500_000,
            },
            conversation: conversation(),
            transferred: false,
            repeated: false,
        };
        const { container } = build();

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        await user.clear(field);
        await user.type(field, "Caption one");
        const input = container.querySelector(
            '.poph-conv-composer input[type="file"]',
        ) as HTMLInputElement;
        expect(input).not.toBeNull();
        expect(input.accept).toContain("application/pdf");
        await user.upload(
            input,
            new File(["content"], "sheet.pdf", { type: "application/pdf" }),
        );
        expect(screen.getByText("sheet.pdf")).toBeInTheDocument();
        const send = screen.getByRole("button", { name: "Send" });
        await waitFor(() => expect(send).toBeEnabled());
        await user.click(send);

        await waitFor(() => expect(FakeUploadXHR.instances).toHaveLength(1));
        const xhr = FakeUploadXHR.instances[0];
        expect(xhr?.method).toBe("POST");
        expect(xhr?.url).toBe(`/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/files`);
        expect(xhr?.headers["authorization"]).toBe("Bearer poph_test_token");
        expect(xhr?.headers["if-match"]).toBe("3");
        const form = xhr?.body as FormData;
        expect(form.get("caption")).toBe("Caption one");
        expect((form.get("file") as File).name).toBe("sheet.pdf");
        expect(form.get("client_message_id")).not.toBe("");

        await waitFor(() => {
            expect(screen.getByText("Caption one")).toBeInTheDocument();
        });
        expect(screen.getAllByText("sheet.pdf").length).toBeGreaterThanOrEqual(2);
        await waitFor(() => expect(field).toHaveValue(""));
    });

    it("never fetches avatars for a site conversation", async () => {
        const server = install({
            conversation: conversation({
                channel: "site",
                external_peer: null,
                integration_id: null,
                avatar_version: "ignored",
                account_avatar_version: "ignored-account",
            }),
            avatar: avatarBytes,
        });
        const { container } = build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(container.querySelectorAll(".poph-conv-msg").length).toBeGreaterThan(0);
        });
        expect(container.querySelectorAll(".poph-conv-head__avatar img")).toHaveLength(0);
        expect(container.querySelectorAll(".poph-conv-msg__avatar img")).toHaveLength(0);
        expect(server.callsFor("GET", "/conversations/conv_1/avatar")).toHaveLength(0);
    });

    it("reloads the detail and enables send and reopen when conversation.updated closes the open conversation", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        let detailBody = conversation();
        const server = install({
            conversationProvider: () => detailBody,
            events: stream,
        });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeEnabled();
        const detailBefore = detailCalls(server);
        const messagesBefore = messageCalls(server);
        expect(detailBefore).toBe(1);

        detailBody = conversation({ status: "closed", version: 4 });
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 20\nevent: conversation.updated\ndata: {"seq":20,"conversation_id":"conv_1","kind":"conversation.updated","payload":{"conversation_id":"conv_1","status":"closed","assignee_id":"actor_1","target_department_id":"dep_1"}}\n\n',
                ),
            );
        });

        await waitFor(() => {
            expect(detailCalls(server)).toBe(detailBefore + 1);
        });
        await waitFor(() => {
            expect(field).toBeEnabled();
        });
        expect(field).toHaveAttribute("placeholder", "Closed conversation — write to reopen it");
        expect(
            screen.getByText(
                "Sending reopens the conversation and assigns it to you. The AI does not reply while it is with you.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("This conversation is closed. Reopen it to reply.")).toBeNull();
        expect(screen.getByRole("button", { name: "Send and reopen" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
        expect(screen.getByRole("button", { name: "Reopen" })).toBeInTheDocument();
        expect(messageCalls(server)).toBeGreaterThan(messagesBefore);
    });

    it("refreshes can_react of loaded messages when the conversation closes and reopens", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        const loaded = [
            message({
                id: "msg_1",
                text: "First customer message",
                can_react: true,
                reactions: [],
                reactions_revision: 0,
            }),
            message({
                id: "msg_2",
                direction: "out",
                role: "assistant",
                origin: "agent",
                author_name: "Bia",
                text: "Agent reply",
                created_at: 1_700_000_120_000,
                can_react: true,
                reactions: [],
                reactions_revision: 0,
            }),
        ];
        const newMessage = message({
            id: "msg_3",
            direction: "out",
            role: "assistant",
            origin: "agent",
            author_name: "Bia",
            text: "New agent reply",
            created_at: 1_700_000_420_000,
            can_react: true,
            reactions: [],
            reactions_revision: 0,
        });
        let current = conversation({ status: "open", assignee_id: null, version: 3 });
        let pending: Array<Record<string, unknown>> = [];
        let includeLoadedAtCursor = false;
        const server = install({
            conversationProvider: () => current,
            events: stream,
            messagesFor: (call) => {
                const cursor = new URL(call.url, "http://localhost").searchParams.get("cursor");
                if (cursor === null) return { items: loaded, next_cursor: null };
                return {
                    items: pending.filter((item) =>
                        includeLoadedAtCursor
                            ? String(item.id) >= cursor
                            : String(item.id) > cursor,
                    ),
                    next_cursor: null,
                };
            },
            reactions: (call) => {
                const request = new URL(call.url, "http://localhost");
                const ids = (request.searchParams.get("message_ids") ?? "")
                    .split(",")
                    .filter((id) => id !== "");
                return {
                    status: 200,
                    body: {
                        items: ids.map((id) => ({
                            message_id: id,
                            reactions: [],
                            reactions_revision: 0,
                            can_react: current.status !== "closed",
                        })),
                    },
                };
            },
        });
        const { container } = build();

        expect(await screen.findByText("First customer message")).toBeInTheDocument();
        const triggers = () =>
            Array.from(container.querySelectorAll<HTMLButtonElement>(".poph-reaction-trigger"));
        const reactionCalls = () =>
            server.callsFor("GET", `/conversations/${CONVERSATION}/reactions`);
        await waitFor(() => {
            expect(triggers()).toHaveLength(2);
            expect(
                triggers().every((trigger) => trigger.getAttribute("data-can-react") === "true"),
            ).toBe(true);
        });

        current = conversation({ status: "closed", assignee_id: null, version: 4 });
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 70\nevent: conversation.updated\ndata: {"seq":70,"conversation_id":"conv_1","kind":"conversation.updated","payload":{"conversation_id":"conv_1","status":"closed"}}\n\n',
                ),
            );
        });
        await waitFor(() => expect(detailCalls(server)).toBe(2));
        await waitFor(() => expect(reactionCalls()).toHaveLength(1));
        await waitFor(() => {
            expect(triggers()).toHaveLength(2);
            expect(
                triggers().every((trigger) => trigger.getAttribute("aria-disabled") === "true"),
            ).toBe(true);
            expect(
                triggers().every((trigger) => trigger.getAttribute("data-can-react") === null),
            ).toBe(true);
        });

        current = conversation({ status: "open", assignee_id: null, version: 5 });
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 71\nevent: conversation.updated\ndata: {"seq":71,"conversation_id":"conv_1","kind":"conversation.updated","payload":{"conversation_id":"conv_1","status":"open"}}\n\n',
                ),
            );
        });
        await waitFor(() => expect(detailCalls(server)).toBe(3));
        await waitFor(() => expect(reactionCalls()).toHaveLength(2));
        await waitFor(() => {
            expect(triggers()).toHaveLength(2);
            expect(
                triggers().every(
                    (trigger) =>
                        trigger.getAttribute("data-can-react") === "true" &&
                        trigger.getAttribute("aria-disabled") === null,
                ),
            ).toBe(true);
        });

        pending = [newMessage];
        const beforeNew = messageCalls(server);
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 72\nevent: message.created\ndata: {"seq":72,"conversation_id":"conv_1","kind":"message.created","payload":{"conversation_id":"conv_1","message_id":"msg_3"}}\n\n',
                ),
            );
        });
        expect(await screen.findByText("New agent reply")).toBeInTheDocument();
        await waitFor(() => expect(messageCalls(server)).toBeGreaterThan(beforeNew));
        await waitFor(() => expect(triggers()).toHaveLength(3));
        expect(screen.getAllByText("New agent reply")).toHaveLength(1);

        includeLoadedAtCursor = true;
        const beforeRepeat = messageCalls(server);
        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 73\nevent: message.created\ndata: {"seq":73,"conversation_id":"conv_1","kind":"message.created","payload":{"conversation_id":"conv_1","message_id":"msg_3"}}\n\n',
                ),
            );
        });
        await waitFor(() => expect(messageCalls(server)).toBeGreaterThan(beforeRepeat));
        await waitFor(() => {
            expect(triggers()).toHaveLength(3);
            expect(screen.getAllByText("New agent reply")).toHaveLength(1);
        });
        expect(container.querySelectorAll('[data-message-id="msg_1"]')).toHaveLength(1);
        expect(container.querySelectorAll('[data-message-id="msg_2"]')).toHaveLength(1);
        expect(container.querySelectorAll('[data-message-id="msg_3"]')).toHaveLength(1);
    }, 15_000);

    it("ignores a conversation.updated event for another conversation", async () => {
        const encoder = new TextEncoder();
        let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(controller) {
                streamController = controller;
            },
        });
        const server = install({ events: stream });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeEnabled();
        const detailBefore = detailCalls(server);
        const messagesBefore = messageCalls(server);

        act(() => {
            streamController?.enqueue(
                encoder.encode(
                    'id: 30\nevent: conversation.updated\ndata: {"seq":30,"conversation_id":"conv_other","kind":"conversation.updated","payload":{"conversation_id":"conv_other","status":"closed","assignee_id":"actor_1","target_department_id":"dep_1"}}\n\n',
                ),
            );
            streamController?.enqueue(
                encoder.encode(
                    'id: 31\nevent: message.created\ndata: {"seq":31,"conversation_id":"conv_1","kind":"message.created","payload":{"conversation_id":"conv_1","id":"msg_new"}}\n\n',
                ),
            );
        });

        await waitFor(() => {
            expect(messageCalls(server)).toBeGreaterThan(messagesBefore);
        });
        expect(detailCalls(server)).toBe(detailBefore);
        expect(field).toBeEnabled();
        expect(screen.queryByRole("button", { name: "Reopen" })).toBeNull();
    });

    it("shows no assistant without an assistant avatar or handback in a queued conversation", async () => {
        install({
            conversation: conversation({
                status: "transferred",
                assignee_id: null,
                agent_id: null,
                agent_name: null,
            }),
        });
        const { container } = build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("No assistant", { selector: ".poph-conv-head__tag" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("No assistant", { selector: ".poph-inbox-panel__owner-value" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/No assistant · Reception/)).toBeInTheDocument();
        expect(container.querySelector(".poph-conv-strip__avatar")).toBeNull();
        expect(container.querySelector(".poph-inbox-panel__owner .sofa-avatar")).toBeNull();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
    });

    it("hides handback for a human-owned conversation without an assistant", async () => {
        install({
            conversation: conversation({
                status: "transferred",
                assignee_id: "actor_1",
                agent_id: null,
                agent_name: null,
            }),
        });
        const { container } = build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByText(/You took over this conversation/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        expect(
            container.querySelector(".poph-conv-strip__avatar")?.getAttribute("style"),
        ).not.toContain("poph-agent-ring");
    });

    it("shows the no-assistant error when handback answers 409 conversation_without_assistant", async () => {
        const user = userEvent.setup();
        const server = install({
            conversation: conversation({ status: "open", assignee_id: null }),
            handbackStatus: 409,
            handbackCode: "conversation_without_assistant",
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Take over now" }));
        const handbackButtons = await screen.findAllByRole("button", {
            name: "Hand back to AI",
        });
        await user.click(handbackButtons[0] as HTMLElement);
        const dialog = await screen.findByRole("dialog");
        await user.click(
            within(dialog).getByRole("button", { name: "Hand back to assistant" }),
        );

        expect(
            await screen.findByText(
                "This conversation has no assistant to hand back to.",
            ),
        ).toBeInTheDocument();
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(server.callsFor("POST", `/conversations/${CONVERSATION}/handback`)).toHaveLength(
            1,
        );
    });

    it("keeps send and reopen available for an assistant-less closed conversation and applies the returned state", async () => {
        const user = userEvent.setup();
        const server = install({
            conversation: conversation({
                status: "closed",
                version: 4,
                assignee_id: null,
                agent_id: null,
                agent_name: null,
            }),
            sendReopened: true,
            sendConversation: conversation({
                status: "transferred",
                version: 5,
                assignee_id: "actor_1",
                agent_id: null,
                agent_name: null,
                owner_type: "human",
            }),
        });
        build();

        const field = await screen.findByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeEnabled();
        expect(field).toHaveAttribute("placeholder", "Closed conversation — write to reopen it");
        expect(screen.getByRole("button", { name: "Send and reopen" })).toBeInTheDocument();
        await user.clear(field);
        await user.type(field, "Back again");
        await user.click(screen.getByRole("button", { name: "Send and reopen" }));

        await waitFor(() => {
            expect(
                server.callsFor("POST", `/conversations/${CONVERSATION}/messages`),
            ).toHaveLength(1);
        });
        expect(
            await screen.findByText("Conversation reopened and assigned to you."),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(screen.queryByRole("button", { name: "Send and reopen" })).toBeNull();
        });
        expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
        expect(
            screen.getByText("No assistant", { selector: ".poph-conv-head__tag" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
    });

    it("shows a member-line conversation as the owner's WhatsApp without no assistant or handback", async () => {
        const server = install({
            people: [{ actor_id: "user:alice", display_name: "Alice Prado" }],
            conversation: conversation({
                status: "transferred",
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                assignee_id: "user:alice",
                target_department_id: null,
                owner_type: "human",
                integration_id: "int_1",
            }),
            messages: [
                message({ text: "What does the check-up cost?" }),
                message({
                    id: "msg_2",
                    direction: "out",
                    role: "assistant",
                    origin: "human",
                    author_id: "user:alice",
                    author_name: "Alice Prado",
                    text: "I can help with the appointment.",
                    created_at: 1_700_000_120_000,
                }),
            ],
        });
        server.respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "int_1",
                        agent_id: null,
                        kind: "whatsapp",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: true,
                        configuration: { phone: "5521973900086" },
                    },
                    {
                        id: "int_2",
                        agent_id: "agent_1",
                        kind: "whatsapp",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: true,
                        configuration: { phone: "+5511999999999" },
                    },
                ],
                next_cursor: null,
            },
        });
        const { container } = build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(
            await screen.findByText("Alice Prado's WhatsApp", {
                selector: ".poph-conv-head__tag",
            }),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(screen.getByTestId("location")).toHaveTextContent(
                `/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`,
            );
        });
        expect(
            await screen.findByText("Alice Prado", {
                selector: ".poph-inbox-panel__owner-value",
            }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Alice Prado's WhatsApp", {
                selector: ".poph-inbox-panel__owner-status",
            }),
        ).toBeInTheDocument();
        expect(container.querySelector(".poph-inbox-panel__owner .sofa-avatar")).not.toBeNull();
        expect(container.querySelector(".poph-conv-strip__text")?.textContent).toContain(
            "Alice Prado's WhatsApp",
        );
        expect(
            await screen.findByText("WhatsApp · via +55 (21) 97390-0086"),
        ).toBeInTheDocument();
        expect(screen.queryByText(/No assistant/)).toBeNull();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        expect(screen.queryByRole("menuitem", { name: "Hand back to assistant" })).toBeNull();
        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeEnabled();
    });

    it("redirects a member-line conversation from the inbox route to the internal line route", async () => {
        install({
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                assignee_id: "user:alice",
                target_department_id: null,
            }),
        });
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(screen.getByTestId("location")).toHaveTextContent(
                `/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`,
            );
        });
        expect(screen.getByRole("heading", { level: 1, name: "Ana Paula" })).toBeInTheDocument();
    });

    it("keeps a company-line conversation on the inbox route", async () => {
        install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(screen.getByTestId("location")).toHaveTextContent(
                `/orgs/${ORG}/inbox/${CONVERSATION}`,
            );
        });
    });

    it("keeps a member-line conversation on the internal line route when opened there", async () => {
        install({
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                assignee_id: "user:alice",
                target_department_id: null,
            }),
        });
        build(`/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByTestId("location")).toHaveTextContent(
            `/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`,
        );
    });
});

describe("conversation view via number", () => {
    it("shows the WhatsApp number on the channel line with two numbers", async () => {
        const server = install({
            conversation: conversation({ integration_id: "int_1" }),
        });
        server.respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "int_1",
                        agent_id: "agent_1",
                        kind: "whatsapp",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: true,
                        configuration: { phone: "5521973900086" },
                    },
                    {
                        id: "int_2",
                        agent_id: "agent_1",
                        kind: "whatsapp",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: true,
                        configuration: { phone: "+5511999999999" },
                    },
                ],
                next_cursor: null,
            },
        });
        build();

        expect(
            await screen.findByText("WhatsApp · via +55 (21) 97390-0086"),
        ).toBeInTheDocument();
    });
});

describe("conversation view replies", () => {
    const replyTargetMessage = message({
        id: "msg_1",
        can_reply: true,
    });

    const incomingOnly = [
        replyTargetMessage,
        message({
            id: "msg_2",
            direction: "out",
            role: "assistant",
            origin: "human",
            author_name: "Marina Souza",
            text: "I can help with the appointment.",
            created_at: 1_700_000_300_000,
            can_reply: true,
        }),
    ];

    const linkedReply = {
        message_id: "msg_1",
        state: "linked",
        author: {
            kind: "contact",
            id: null,
            name: "Ana Paula",
            participant_number: null,
        },
        kind: "text",
        text: "What does the check-up cost?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
    };

    beforeEach(() => {
        resetDrafts();
    });

    async function chooseReply(messageId: string): Promise<void> {
        const row = document.querySelector(
            `[data-message-id="${messageId}"]`,
        ) as HTMLElement | null;
        if (row === null) throw new Error("message row not found");
        await userEvent.setup().click(
            within(row).getByRole("button", { name: "More message actions" }),
        );
        await userEvent.setup().click(
            await screen.findByRole("menuitem", { name: "Reply" }),
        );
    }

    it("sends the citation on the text route and shows the returned quote", async () => {
        const user = userEvent.setup();
        const server = install({
            messages: incomingOnly,
            sendReply: linkedReply,
        });
        build();

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        await screen.findByText("What does the check-up cost?");
        await chooseReply("msg_1");

        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Esc cancels the reply")).toBeInTheDocument();
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        await waitFor(() => expect(field).toHaveFocus());
        await user.type(field, "Good morning, Ana!");
        await user.click(screen.getByRole("button", { name: "Send" }));

        await waitFor(() =>
            expect(
                server.callsFor("POST", `/conversations/${CONVERSATION}/messages`),
            ).toHaveLength(1),
        );
        const [call] = server.callsFor(
            "POST",
            `/conversations/${CONVERSATION}/messages`,
        );
        expect(call?.body).toMatchObject({
            text: "Good morning, Ana!",
            reply_to_message_id: "msg_1",
        });
        await waitFor(() => expect(field).toHaveValue(""));
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula" }),
        ).toBeNull();
        const sent = document.querySelector(
            '[data-message-id="msg_9"]',
        ) as HTMLElement | null;
        expect(sent).not.toBeNull();
        expect(sent?.querySelector(".poph-reply-quote")).not.toBeNull();
        expect(within(sent as HTMLElement).getByText("What does the check-up cost?", { exact: false })).toBeInTheDocument();
    });

    it("sends the citation on the file route and clears the banner", async () => {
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
        const user = userEvent.setup();
        const server = install({ messages: incomingOnly });
        server.respond("GET", `/conversations/${CONVERSATION}/attachments/att_reply_file`, {
            status: 200,
            text: "pdf-bytes",
            headers: { "content-type": "application/pdf" },
        });
        vi.stubGlobal("XMLHttpRequest", FakeUploadXHR);
        FakeUploadXHR.instances = [];
        FakeUploadXHR.responseBody = {
            message: message({
                id: "msg_file",
                direction: "out",
                role: "assistant",
                origin: "human",
                author_name: "Marina Souza",
                text: "Caption",
                attachments: [
                    {
                        id: "att_reply_file",
                        name: "sheet.pdf",
                        mime: "application/pdf",
                        size_bytes: 7,
                        url: null,
                    },
                ],
                created_at: 1_700_000_500_000,
                reply: linkedReply,
            }),
            outbox: {
                id: "out_2",
                turn_id: "turn_1",
                kind: "file",
                state: "pending",
                created_at: 1_700_000_500_000,
            },
            conversation: conversation(),
            transferred: false,
            repeated: false,
        };
        const { container } = build();

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        await screen.findByText("What does the check-up cost?");
        await chooseReply("msg_1");
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        await user.type(field, "Caption");
        const input = container.querySelector(
            '.poph-conv-composer input[type="file"]',
        ) as HTMLInputElement;
        if (input === null) throw new Error("file input not rendered");
        await user.upload(
            input,
            new File(["content"], "sheet.pdf", { type: "application/pdf" }),
        );
        await user.click(screen.getByRole("button", { name: "Send" }));

        await waitFor(() => expect(FakeUploadXHR.instances).toHaveLength(1));
        const form = FakeUploadXHR.instances[0]?.body as FormData;
        expect(form.get("reply_to_message_id")).toBe("msg_1");
        expect(form.get("caption")).toBe("Caption");
        await waitFor(() =>
            expect(
                screen.queryByRole("group", { name: "Replying to Ana Paula" }),
            ).toBeNull(),
        );
        await waitFor(() => expect(field).toHaveValue(""));
    });

    it("uses Alt+R for the focused message or the last received one from the field", async () => {
        install({ messages: incomingOnly });
        build();

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        await screen.findByText("What does the check-up cost?");
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        field.focus();
        fireEvent.keyDown(field, { key: "r", code: "KeyR", altKey: true });

        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula" }),
        ).toBeInTheDocument();
        expect(
            within(screen.getByRole("group", { name: "Replying to Ana Paula" })).getByText(
                "What does the check-up cost?",
                { exact: false },
            ),
        ).toBeInTheDocument();
        await userEvent
            .setup()
            .click(screen.getByRole("button", { name: "Cancel reply" }));

        const row = document.querySelector(
            '[data-message-id="msg_2"]',
        ) as HTMLElement | null;
        if (row === null) throw new Error("message row not found");
        row.focus();
        fireEvent.keyDown(row, { key: "r", code: "KeyR", altKey: true });
        expect(
            screen.getByRole("group", { name: "Replying to Marina Souza" }),
        ).toBeInTheDocument();
        expect(
            within(
                screen.getByRole("group", { name: "Replying to Marina Souza" }),
            ).getByText("I can help with the appointment.", { exact: false }),
        ).toBeInTheDocument();
    });

    it("drops the banner, keeps the text and warns when the reply target is gone", async () => {
        const user = userEvent.setup();
        const server = install({
            messages: incomingOnly,
            sendStatus: 404,
            sendErrorCode: "reply_target_not_found",
        });
        build();

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        await screen.findByText("What does the check-up cost?");
        await chooseReply("msg_1");
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        await user.type(field, "Still here");
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(
            await screen.findByText(
                "The message you were replying to no longer exists.",
            ),
        ).toBeInTheDocument();
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula" }),
        ).toBeNull();
        expect(field).toHaveValue("Still here");
        expect(
            server.callsFor("POST", `/conversations/${CONVERSATION}/messages`),
        ).toHaveLength(1);
    });
});
