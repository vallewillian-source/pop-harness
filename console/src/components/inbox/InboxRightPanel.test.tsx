import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { InboxRightPanel } from "./InboxRightPanel";
import { ConsoleModeProvider } from "../shell/mode";
import type { InboxConversation } from "../../api/inbox";
import type { ConversationAbilities } from "./conversationData";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { setLocale } from "../../i18n";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_teste",
            scope: "org",
            orgs: [],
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
        level: "write",
    }),
}));

const ORG = "org_1";
const CONVERSATION = "conv_1";

const DEPARTMENTS = [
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
    {
        id: "dep_2",
        org_id: ORG,
        name: "Billing",
        description: "",
        status: "active",
        created_at: 1,
        updated_at: 1,
        version: 1,
    },
];

const ABILITIES: ConversationAbilities = {
    canReply: true,
    canTakeover: true,
    canHandback: true,
    canAssignSelf: true,
    canAssignOthers: true,
    canClose: true,
    canReopen: true,
    canMarkRead: true,
};

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: "Check-up values",
        target_department_id: "dep_1",
        assignee_id: null,
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_300_000,
        last_message_at: 1_700_000_300_000,
        ...overrides,
    };
}

function install(
    people: Array<{ actor_id: string; display_name: string }> = [],
): FakeServer {
    const server = new FakeServer();
    server
        .respond("GET", "/members", {
            status: 200,
            body: {
                items: [
                    {
                        department_id: "dep_1",
                        actor_ids: [
                            "actor_1",
                            "user_2",
                            ...people.map((person) => person.actor_id),
                        ],
                        actors: people,
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", "/assistant/threads?limit=50", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .install();
    return server;
}

function renderPanel(
    overrides: Partial<Parameters<typeof InboxRightPanel>[0]> = {},
    wrapper?: typeof ConsoleModeProvider,
) {
    const handlers = {
        onClose: vi.fn(),
        onReopen: vi.fn(),
        onAssign: vi.fn(),
        onTransferDepartment: vi.fn(),
    };
    const base: Parameters<typeof InboxRightPanel>[0] = {
        orgId: ORG,
        conversation: conversation(),
        channelLabel: "WhatsApp",
        departments: DEPARTMENTS,
        owner: "ai",
        abilities: ABILITIES,
        actorId: "actor_1",
        attachments: [],
        busy: false,
        lastEventId: 42,
        lastOutboxState: null,
        ...handlers,
    };
    const view = render(<InboxRightPanel {...base} {...overrides} />, { wrapper });
    const update = (next: Partial<Parameters<typeof InboxRightPanel>[0]>) =>
        view.rerender(<InboxRightPanel {...base} {...next} />);
    return { view, handlers, update };
}

beforeEach(() => {
    setLocale("en-US");
    window.localStorage.clear();
    clearPeopleCache();
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    clearPeopleCache();
    vi.unstubAllGlobals();
});

describe("inbox right panel", () => {
    it("renders the three essential levels with the owner actions", () => {
        install();
        renderPanel();

        expect(screen.getByText("HANDLING")).toBeInTheDocument();
        expect(screen.getByText("CONTACT & CHANNEL")).toBeInTheDocument();
        expect(screen.getByText("CONTEXT & ATTACHMENTS")).toBeInTheDocument();
        expect(screen.getByText("Bia")).toBeInTheDocument();
        expect(screen.getByText("AI replying on its own")).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "Transfer" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: /Take over|Hand back/ })).toBeNull();
        expect(screen.getByRole("button", { name: "End conversation" })).toBeInTheDocument();
        expect(screen.queryByText("TECHNICAL DATA & DELIVERY")).toBeNull();
        expect(screen.queryByText(/SLA|JEV|Favorite|Favourite/i)).toBeNull();
    });

    it("runs the department and assignee selects", async () => {
        const user = userEvent.setup();
        install();
        const { handlers } = renderPanel();
        await screen.findByRole("option", { name: "user_2" });

        await user.selectOptions(screen.getByLabelText("Department"), "dep_2");
        expect(handlers.onTransferDepartment).toHaveBeenCalledWith("dep_2");

        await user.selectOptions(screen.getByLabelText("Responsible"), "user_2");
        expect(handlers.onAssign).toHaveBeenCalledWith("user_2");
    });

    it("has no mode switch of its own and hides the technical block in Essential", async () => {
        install();
        renderPanel({ lastOutboxState: "sent" });
        await screen.findByRole("option", { name: "user_2" });

        expect(screen.queryByRole("button", { name: /mode|Essential|Advanced/i })).not.toBeInTheDocument();
        expect(screen.queryByText("TECHNICAL DATA & DELIVERY")).not.toBeInTheDocument();
    });

    it("follows the Console's Advanced mode for the technical block", async () => {
        install();
        window.localStorage.setItem("poph-console.mode", "advanced");
        renderPanel({ lastOutboxState: "sent" }, ConsoleModeProvider);
        await screen.findByRole("option", { name: "user_2" });

        expect(screen.getByText("TECHNICAL DATA & DELIVERY")).toBeInTheDocument();
        expect(screen.getByText(CONVERSATION)).toBeInTheDocument();
        expect(screen.getByText("whatsapp")).toBeInTheDocument();
        expect(screen.getByText("sent")).toBeInTheDocument();
        expect(screen.getByText("42")).toBeInTheDocument();
    });

    it("says when a per-conversation outbox count is not available", async () => {
        install();
        window.localStorage.setItem("poph-console.mode", "advanced");
        renderPanel({ lastOutboxState: null }, ConsoleModeProvider);

        expect(screen.getByText("No per-conversation count in the API")).toBeInTheDocument();
    });

    it("switches between details and the assistant tab", async () => {
        const user = userEvent.setup();
        install();
        renderPanel();

        await user.click(screen.getByRole("tab", { name: "POP Bot" }));
        expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
        expect(screen.queryByText("HANDLING")).toBeNull();

        await user.click(screen.getByRole("tab", { name: "Details" }));
        expect(screen.getByText("HANDLING")).toBeInTheDocument();
    });

    it("shows the closed owner and reopens", async () => {
        const user = userEvent.setup();
        install();
        const { handlers } = renderPanel({
            conversation: conversation({ status: "closed" }),
            owner: "closed",
        });

        expect(screen.getByText("Closed")).toBeInTheDocument();
        expect(screen.queryByLabelText("Department")).toBeNull();
        await user.click(screen.getByRole("button", { name: "Reopen conversation" }));
        expect(handlers.onReopen).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole("button", { name: "End conversation" })).toBeNull();
    });

    it("shows you as the owner and keeps You selected for a user: prefixed assignee", async () => {
        install();
        renderPanel({
            conversation: conversation({ status: "transferred", assignee_id: "user:actor_1" }),
            owner: "human",
        });

        expect(screen.getByText("You", { selector: ".poph-inbox-panel__owner-value" })).toBeInTheDocument();
        expect(screen.getByText("Handling now · AI paused")).toBeInTheDocument();
        await screen.findByRole("option", { name: "user_2" });
        const responsible = screen.getByLabelText("Responsible") as HTMLSelectElement;
        expect(responsible.selectedOptions[0]?.textContent).toBe("You");
        expect(screen.queryByRole("option", { name: "user:actor_1" })).toBeNull();
    });

    it("downloads an attachment through the authenticated helper", async () => {
        const user = userEvent.setup();
        const server = install();
        server.respond("GET", `/conversations/${CONVERSATION}/attachments/att_1`, {
            status: 200,
            text: "pdf-bytes",
            headers: { "content-type": "application/pdf" },
        });
        const createObjectURL = vi.fn(() => "blob:panel-1");
        const revokeObjectURL = vi.fn();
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
        const downloads: string[] = [];
        const click = vi
            .spyOn(HTMLAnchorElement.prototype, "click")
            .mockImplementation(function capture(this: HTMLAnchorElement) {
                downloads.push(this.download);
            });
        renderPanel({
            attachments: [
                { id: "att_1", name: "exam.pdf", url: null, mime: "application/pdf", sizeBytes: 2048 },
            ],
        });

        expect(screen.getByText("exam.pdf")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Download" }));
        await waitFor(() => {
            expect(
                server.callsFor(
                    "GET",
                    `/conversations/${CONVERSATION}/attachments/att_1`,
                ),
            ).toHaveLength(1);
        });
        await waitFor(() => expect(downloads).toEqual(["exam.pdf"]));
        expect(server.calls[0]?.url).not.toMatch(/https?:|whatsapp|bucket/i);
        click.mockRestore();
    });

    it("shows the unavailable state with retry when the download fails", async () => {
        const user = userEvent.setup();
        let status = 404;
        const server = install();
        server.respond("GET", `/conversations/${CONVERSATION}/attachments/att_1`, () => {
            if (status === 404) {
                return { status: 404, body: { code: "not_found", message: "missing" } };
            }
            return {
                status: 200,
                text: "pdf-bytes",
                headers: { "content-type": "application/pdf" },
            };
        });
        const createObjectURL = vi.fn(() => "blob:panel-2");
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
        const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
        renderPanel({
            attachments: [
                { id: "att_1", name: "exam.pdf", url: null, mime: "application/pdf", sizeBytes: 2048 },
            ],
        });

        await user.click(screen.getByRole("button", { name: "Download" }));
        expect(await screen.findByText("File unavailable")).toBeInTheDocument();
        expect(screen.getByText("exam.pdf")).toBeInTheDocument();
        status = 200;
        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() =>
            expect(
                server.callsFor("GET", `/conversations/${CONVERSATION}/attachments/att_1`),
            ).toHaveLength(2),
        );
        await waitFor(() => expect(click).toHaveBeenCalled());
        click.mockRestore();
    });

    it("shows the empty context when there is no summary or attachment", () => {
        install();
        renderPanel({
            conversation: conversation({ summary: null }),
        });

        expect(
            screen.getByText("No summary or attachments in this conversation."),
        ).toBeInTheDocument();
    });

    it("waits for the members before offering them", async () => {
        install();
        renderPanel();

        await waitFor(() => {
            expect(screen.getByRole("option", { name: "user_2" })).toBeInTheDocument();
        });
    });

    it("shows the via number on the channel line only when provided", () => {
        install();
        const { view } = renderPanel({ viaNumber: "+55 (21) 97390-0086" });
        expect(screen.getByText("WhatsApp · via +55 (21) 97390-0086")).toBeInTheDocument();

        view.unmount();
        install();
        renderPanel();
        expect(screen.queryByText(/via \+55/)).toBeNull();
    });

    it("shows the contact phone formatted", () => {
        install();
        renderPanel();

        expect(screen.getByText("+55 (11) 99999-0000")).toBeInTheDocument();
        expect(screen.queryByText("5511999990000")).toBeNull();
    });

    it("shows the contact name and follows the reloaded conversation", () => {
        install();
        const { update } = renderPanel();
        const section = screen
            .getByRole("heading", { name: "CONTACT & CHANNEL" })
            .closest("section");
        expect(section).not.toBeNull();
        const contact = section as HTMLElement;
        expect(within(contact).getByText("Contact name")).toBeInTheDocument();
        expect(within(contact).getByText("Ana Paula")).toBeInTheDocument();

        update({ conversation: conversation({ client_name: "Ana Paula Renamed" }) });
        const reloaded = screen
            .getByRole("heading", { name: "CONTACT & CHANNEL" })
            .closest("section") as HTMLElement;
        expect(within(reloaded).getByText("Ana Paula Renamed")).toBeInTheDocument();
        expect(within(reloaded).queryByText("Ana Paula")).toBeNull();
        expect(within(reloaded).getByText("+55 (11) 99999-0000")).toBeInTheDocument();
    });

    it.each(["123@lid", "120363000000000000@g.us"])("keeps the peer %j as it is", (peer) => {
        install();
        renderPanel({ conversation: conversation({ external_peer: peer }) });

        expect(screen.getByText(peer)).toBeInTheDocument();
    });

    it("copies the raw conversation id, never the formatted phone", async () => {
        const user = userEvent.setup();
        const writeText = vi.fn(async () => undefined);
        Object.defineProperty(navigator, "clipboard", {
            configurable: true,
            value: { writeText },
        });
        install();
        window.localStorage.setItem("poph-console.mode", "advanced");
        renderPanel({ lastOutboxState: "sent" }, ConsoleModeProvider);

        expect(screen.getByText("+55 (11) 99999-0000")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Copy" }));

        expect(writeText).toHaveBeenCalledTimes(1);
        expect(writeText).toHaveBeenCalledWith(CONVERSATION);
        expect(await screen.findByRole("button", { name: "Copied" })).toBeInTheDocument();
    });

    it("shows no assistant with no avatar or AI fallback for an assistant-less conversation", () => {
        install();
        const { view } = renderPanel({
            conversation: conversation({
                agent_id: null,
                agent_name: "Bia",
                agent_avatar_version: "ver_1",
                agent_avatar_border_color: "teal",
            }),
        });

        expect(
            screen.getByText("No assistant", { selector: ".poph-inbox-panel__owner-value" }),
        ).toBeInTheDocument();
        expect(screen.queryByText("Bia")).toBeNull();
        expect(screen.queryByText("AI replying on its own")).toBeNull();
        expect(screen.getByText("Waiting for someone from Reception")).toBeInTheDocument();
        expect(
            view.container.querySelector(".poph-inbox-panel__owner .sofa-avatar"),
        ).toBeNull();
    });

    it("shows no assistant in the owner line of a queued conversation without an avatar", () => {
        install();
        const { view } = renderPanel({
            owner: "queue",
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                status: "transferred",
                owner_type: "queue",
            }),
        });

        expect(
            screen.getByText("No assistant", { selector: ".poph-inbox-panel__owner-value" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Waiting for someone from Reception")).toBeInTheDocument();
        expect(
            view.container.querySelector(".poph-inbox-panel__owner .sofa-avatar"),
        ).toBeNull();
    });

    it("shows the member owner row with a member avatar and the member WhatsApp label", async () => {
        install([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        const { view } = renderPanel({
            owner: "human",
            viaNumber: "+55 (21) 97390-0086",
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                status: "transferred",
                owner_type: "human",
                assignee_id: "user:alice",
                target_department_id: null,
            }),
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
        expect(screen.queryByText("No assistant")).toBeNull();
        const avatar = view.container.querySelector(
            ".poph-inbox-panel__owner .sofa-avatar",
        ) as HTMLElement;
        expect(avatar).not.toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
        expect(screen.getByText("WhatsApp · via +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByLabelText("Responsible")).toHaveValue("user:alice");
        expect(screen.getByRole("option", { name: "Alice Prado" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "Transfer" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "End conversation" })).toBeInTheDocument();
    });

    it("falls back to the actor id when the member person is unknown", async () => {
        install();
        renderPanel({
            owner: "human",
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:ghost",
                status: "transferred",
                owner_type: "human",
                assignee_id: "user:ghost",
            }),
        });

        await screen.findByRole("option", { name: "user_2" });
        expect(
            screen.getByText("ghost", { selector: ".poph-inbox-panel__owner-value" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("ghost's WhatsApp", { selector: ".poph-inbox-panel__owner-status" }),
        ).toBeInTheDocument();
        expect(screen.queryByText("No assistant")).toBeNull();
    });

    it("falls back to the actor id when the people request fails", async () => {
        const server = new FakeServer()
            .respond("GET", "/members", {
                status: 500,
                body: { code: "internal", message: "members unavailable" },
            })
            .respond("GET", "/assistant/threads?limit=50", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .install();
        renderPanel({
            owner: "human",
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:ghost",
                status: "transferred",
                owner_type: "human",
                assignee_id: "user:ghost",
            }),
        });

        expect(
            screen.getByText("ghost", { selector: ".poph-inbox-panel__owner-value" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("ghost's WhatsApp", { selector: ".poph-inbox-panel__owner-status" }),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(server.callsFor("GET", "/members").length).toBeGreaterThanOrEqual(1);
        });
        expect(screen.queryByText("No assistant")).toBeNull();
    });
});

describe("inbox right panel agent avatar", () => {
    const createObjectURL = vi.fn();
    const revokeObjectURL = vi.fn();
    let objectUrlSequence = 0;

    beforeEach(() => {
        objectUrlSequence = 0;
        createObjectURL.mockReset();
        createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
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
    });

    function ownerAvatar(container: HTMLElement): HTMLElement {
        return container.querySelector(".poph-inbox-panel__owner .sofa-avatar") as HTMLElement;
    }

    it("shows the custom agent photo with the chosen ring when the AI owns the conversation", async () => {
        const server = install();
        server.respond("GET", "/agents/agent_1/avatar", {
            status: 200,
            text: "agent-image-bytes",
            headers: {
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
                etag: '"ver_1"',
            },
        });
        const { view } = renderPanel({
            conversation: conversation({
                agent_avatar_version: "ver_1",
                agent_avatar_border_color: "teal",
            }),
        });

        await waitFor(() => {
            expect(ownerAvatar(view.container).querySelector("img")).not.toBeNull();
        });
        const avatar = ownerAvatar(view.container);
        expect(avatar.querySelector("img")?.getAttribute("src")).toMatch(/^blob:/);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-teal)",
        );
    });

    it("keeps the purple members ring for the human owner even with agent fields present", () => {
        const server = install();
        server.respond("GET", "/agents/agent_1/avatar", {
            status: 200,
            text: "agent-image-bytes",
            headers: { "cache-control": "private, max-age=60" },
        });
        const { view } = renderPanel({
            owner: "human",
            conversation: conversation({
                assignee_id: "actor_1",
                agent_avatar_version: "ver_1",
                agent_avatar_border_color: "teal",
            }),
        });

        const avatar = ownerAvatar(view.container);
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
    });
});
