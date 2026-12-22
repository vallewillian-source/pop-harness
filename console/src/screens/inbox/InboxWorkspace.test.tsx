import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import {
    INBOX_PANEL_STORAGE_KEY,
    InboxWorkspace,
    InboxWorkspaceEmpty,
} from "./InboxWorkspace";
import { ConversationView } from "./ConversationView";
import { InternalChat } from "./InternalChat";
import { InternalInboxProvider } from "../../components/inbox/internalInbox";
import { FakeServer } from "../../testing/server";
import { AssistantDockContext, type AssistantDock } from "../../components/shell/assistantDock";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_teste",
            scope: "org",
            orgs: [{ id: "org_1", name: "Aurora Clinic", slug: "aurora", status: "active" }],
            kind: "human",
            role: "manager",
            level: "write",
            user: {
                id: "actor_1",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: true,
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
        unread: 1,
        ...overrides,
    };
}

const PAGE = { items: [conversation()], next_cursor: null };

const MESSAGES = {
    items: [
        {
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
        },
    ],
    next_cursor: null,
};

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

function install(options: { conversation?: Record<string, unknown>; personal?: unknown[] } = {}): FakeServer {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/messages`, {
            status: 200,
            body: MESSAGES,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/turns`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/read`, {
            status: 200,
            body: {
                conversation_id: CONVERSATION,
                actor_id: "actor_1",
                last_read_message_id: null,
                updated_at: 1,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}`, {
            status: 200,
            body: options.conversation ?? conversation(),
        })
        .respond(
            "GET",
            `/admin/v1/orgs/${ORG}/conversations?limit=200&sort=recent&line=personal&line_owner=me`,
            {
                status: 200,
                body: { items: options.personal ?? [], next_cursor: null },
            },
        )
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations`, {
            status: 200,
            body: PAGE,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/internal-conversations`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/events`, { status: 200, stream: openStream() })
        .install();
}

function build(path: string, dock?: AssistantDock) {
    const tree = (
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
                    <Route path=":conversationId" element={<ConversationView />} />
                    <Route path="internal" element={<InternalChat />} />
                    <Route path="internal/line/:conversationId" element={<ConversationView />} />
                    <Route path="internal/:conversationId" element={<InternalChat />} />
                </Route>
            </Routes>
        </MemoryRouter>
    );
    return render(
        dock === undefined ? tree : (
            <AssistantDockContext.Provider value={dock}>{tree}</AssistantDockContext.Provider>
        ),
    );
}

function stubViewport(width: number) {
    vi.stubGlobal("matchMedia", (query: string) => {
        const max = /max-width:\s*(\d+)px/.exec(query);
        const min = /min-width:\s*(\d+)px/.exec(query);
        const matches = max
            ? width <= Number(max[1])
            : min
              ? width >= Number(min[1])
              : false;
        return {
            matches,
            media: query,
            onchange: null,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            addListener: vi.fn(),
            removeListener: vi.fn(),
            dispatchEvent: vi.fn(),
        } as unknown as MediaQueryList;
    });
}

function workspace(): HTMLElement {
    const element = document.querySelector(".poph-inbox-workspace");
    if (!(element instanceof HTMLElement)) throw new Error("workspace not rendered");
    return element;
}

beforeEach(() => {
    window.localStorage.clear();
    stubViewport(1920);
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
});

describe("Inbox workspace", () => {
    it("renders the three regions and the empty centre on the inbox index", async () => {
        install();
        build(`/orgs/${ORG}/inbox`);

        expect(await screen.findByText("Ana Paula")).toBeInTheDocument();
        expect(screen.getByText("Select a conversation")).toBeInTheDocument();

        expect(
            screen.getByRole("complementary", { name: "Conversations list" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Conversation" })).toBeInTheDocument();
        const panel = workspace().querySelector("[data-region='panel']");
        expect(panel).not.toBeNull();
        expect(panel).toHaveAttribute("aria-label", "Conversation details");
        expect(panel).toHaveAttribute("hidden");
        expect(document.querySelectorAll("[data-region]")).toHaveLength(3);
    });

    it("keeps the list, the conversation and the panel on a conversation route", async () => {
        install();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`);

        const centre = screen.getByRole("region", { name: "Conversation" });
        const list = screen.getByRole("complementary", { name: "Conversations list" });
        const panel = screen.getByRole("complementary", { name: "Conversation details" });

        expect(
            await within(centre).findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(within(list).getByText("Ana Paula")).toBeInTheDocument();
        expect(within(panel).getByText("Details")).toBeInTheDocument();
        expect(within(centre).getByText("What does the check-up cost?")).toBeInTheDocument();
    });

    it("moves an open assistant into the panel's assistant tab when a conversation loads", async () => {
        window.localStorage.setItem(INBOX_PANEL_STORAGE_KEY, "closed");
        install();
        const close = vi.fn();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`, { open: true, close, show: vi.fn() });

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        expect(close).toHaveBeenCalled();
        expect(workspace()).toHaveAttribute("data-panel", "open");
        const panel = screen.getByRole("complementary", { name: "Conversation details" });
        expect(within(panel).getByRole("tab", { name: /bot$/i })).toHaveAttribute(
            "aria-selected",
            "true",
        );
    });

    it("hands the assistant back to the shell when leaving a conversation on its tab", async () => {
        install();
        const show = vi.fn();
        const view = build(`/orgs/${ORG}/inbox/${CONVERSATION}`, {
            open: true,
            close: vi.fn(),
            show,
        });

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        expect(show).not.toHaveBeenCalled();
        view.unmount();
        expect(show).toHaveBeenCalledTimes(1);
    });

    it("does not reopen the assistant when leaving a conversation on the Details tab", async () => {
        install();
        const show = vi.fn();
        const view = build(`/orgs/${ORG}/inbox/${CONVERSATION}`, {
            open: false,
            close: vi.fn(),
            show,
        });

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        view.unmount();
        expect(show).not.toHaveBeenCalled();
    });

    it("leaves the assistant alone on the inbox index, where there is no panel", async () => {
        install();
        const close = vi.fn();
        build(`/orgs/${ORG}/inbox`, { open: true, close, show: vi.fn() });

        await screen.findByText("Select a conversation");
        expect(close).not.toHaveBeenCalled();
    });

    it("persists the panel toggle across a reload", async () => {
        const user = userEvent.setup();
        install();
        const first = build(`/orgs/${ORG}/inbox/${CONVERSATION}`);

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        expect(workspace()).toHaveAttribute("data-panel", "open");

        await user.click(screen.getByRole("button", { name: "Close details panel" }));
        expect(workspace()).toHaveAttribute("data-panel", "closed");
        expect(window.localStorage.getItem(INBOX_PANEL_STORAGE_KEY)).toBe("closed");

        first.unmount();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`);
        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        expect(workspace()).toHaveAttribute("data-panel", "closed");
        expect(screen.getByRole("button", { name: "Open details panel" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Open details panel" }));
        expect(workspace()).toHaveAttribute("data-panel", "open");
        expect(window.localStorage.getItem(INBOX_PANEL_STORAGE_KEY)).toBe("open");
    });

    it("stacks below 769px and keeps the panel closed by default", async () => {
        stubViewport(600);
        install();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`);

        await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
        expect(workspace()).toHaveAttribute("data-layout", "stacked");
        expect(workspace()).toHaveAttribute("data-has-conversation", "true");
        expect(workspace()).toHaveAttribute("data-panel", "closed");
        expect(workspace()).toHaveClass("poph-inbox-workspace--stacked");
    });

    it.each([768, 390])(
        "renders the details inside the drawer at %ipx and closes it from the panel",
        async (width) => {
            const user = userEvent.setup();
            stubViewport(width);
            window.localStorage.setItem(INBOX_PANEL_STORAGE_KEY, "open");
            install();
            build(`/orgs/${ORG}/inbox/${CONVERSATION}`);

            await screen.findByRole("heading", { level: 1, name: "Ana Paula" });
            expect(workspace()).toHaveClass("poph-inbox-workspace--drawer");
            expect(workspace()).toHaveAttribute("data-panel", "open");
            const panel = screen.getByRole("complementary", {
                name: "Conversation details",
            });
            expect(within(panel).getByText("HANDLING")).toBeInTheDocument();
            expect(within(panel).getByText("CONTACT & CHANNEL")).toBeInTheDocument();
            expect(within(panel).getByText("CONTEXT & ATTACHMENTS")).toBeInTheDocument();
            expect(within(panel).getByLabelText("Department")).toBeInTheDocument();
            expect(within(panel).getByLabelText("Responsible")).toBeInTheDocument();
            expect(within(panel).getByRole("tab", { name: /bot$/i })).toBeInTheDocument();

            await user.click(
                within(panel).getByRole("button", { name: "Collapse panel" }),
            );

            expect(workspace()).toHaveAttribute("data-panel", "closed");
            expect(
                screen.getByRole("heading", { level: 1, name: "Ana Paula" }),
            ).toBeInTheDocument();
        },
    );

    it("shows the department name as the list title when entered with the department parameter", async () => {
        install();
        build(`/orgs/${ORG}/inbox?department=dep_1`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Reception" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Select a conversation")).toBeInTheDocument();
    });

    it("mounts the workspace on both internal routes", async () => {
        install();
        build(`/orgs/${ORG}/inbox/internal`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Internal chats" }),
        ).toBeInTheDocument();
        expect(document.querySelectorAll("[data-region]")).toHaveLength(3);
        expect(workspace()).toHaveAttribute("data-layout", "columns");
        expect(workspace()).toHaveAttribute("data-has-conversation", "false");
        expect(
            screen.queryByRole("button", { name: "Open details panel" }),
        ).not.toBeInTheDocument();
    });

    it("keeps the internas list and panel on a personal line route", async () => {
        const personal = conversation({
            agent_id: null,
            agent_name: null,
            channel_owner_actor_id: "user:alice",
            assignee_id: "actor_1",
            target_department_id: null,
            last_message: {
                text: "Hello from WhatsApp",
                at: 1_700_000_300_000,
                origin: "client",
                author_name: null,
            },
            unread: 0,
        });
        install({ conversation: personal, personal: [personal] });
        build(`/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`);

        const centre = screen.getByRole("region", { name: "Conversation" });
        const list = screen.getByRole("complementary", { name: "Conversations list" });
        expect(
            await within(centre).findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(within(list).getByRole("heading", { level: 1, name: "Internal chats" })).toBeInTheDocument();
        expect(
            within(list).getByRole("link", { name: /Ana Paula/ }),
        ).toHaveAttribute("href", `/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`);
        expect(workspace()).toHaveAttribute("data-panel", "open");
        expect(
            screen.getByRole("complementary", { name: "Conversation details" }),
        ).toBeInTheDocument();
        expect(
            within(centre).getByRole("textbox", { name: "Message to the customer" }),
        ).toBeInTheDocument();
    });

    it("stacks a personal line route below 769px and links back to internals", async () => {
        stubViewport(390);
        const personal = conversation({
            agent_id: null,
            agent_name: null,
            channel_owner_actor_id: "user:alice",
            assignee_id: "actor_1",
            target_department_id: null,
            last_message: {
                text: "Hello from WhatsApp",
                at: 1_700_000_300_000,
                origin: "client",
                author_name: null,
            },
            unread: 0,
        });
        install({ conversation: personal, personal: [personal] });
        build(`/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(workspace()).toHaveAttribute("data-layout", "stacked");
        expect(screen.getByRole("link", { name: "Back to conversations" })).toHaveAttribute(
            "href",
            `/orgs/${ORG}/inbox/internal`,
        );
    });
});
