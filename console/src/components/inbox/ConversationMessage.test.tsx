import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { ConversationMessage as Message } from "../../api/conversation";
import { FakeServer } from "../../testing/server";
import { ConversationMessage, StreamingMessage, SystemEvent } from "./ConversationMessage";

function message(overrides: Partial<Message> = {}): Message {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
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

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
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
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function avatarServer() {
    return new FakeServer()
        .respond("GET", "/avatar", (call) => ({
            status: 200,
            text: "image-bytes",
            headers: {
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
                etag: call.url.includes("kind=account") ? '"account-v1"' : '"contact-v1"',
            },
        }))
        .install();
}

type BuildOptions = {
    channel?: string | null;
    avatarVersions?: { contact: string | null; account: string | null };
};

function buildMessage(overrides: Partial<Message> = {}, options: BuildOptions = {}) {
    return (
        <ul>
            <ConversationMessage
                message={message(overrides)}
                orgId="org_1"
                conversationId="conv_1"
                clientName="Ana Paula"
                agentName="Bia"
                actorName="Marina Souza"
                channel={options.channel}
                avatarVersions={options.avatarVersions}
            />
        </ul>
    );
}

function build(overrides: Partial<Message> = {}, options: BuildOptions = {}) {
    return render(buildMessage(overrides, options));
}

describe("conversation message", () => {
    it("shows the customer, the origin and the time", () => {
        build();

        expect(screen.getByText("Ana Paula")).toBeInTheDocument();
        expect(screen.getByText("CLIENT")).toBeInTheDocument();
        expect(screen.getByText("What does the check-up cost?")).toBeInTheDocument();
        expect(screen.getByText(/\d{2}:\d{2}/)).toBeInTheDocument();
    });

    it("tags the assistant reply and uses the assistant name", () => {
        build({
            id: "msg_2",
            direction: "out",
            origin: "agent",
            text: "The check-up includes an electrocardiogram.",
        });

        expect(screen.getByText("Bia")).toBeInTheDocument();
        expect(screen.getByText("AI ASSISTANT")).toBeInTheDocument();
        expect(screen.getByText("The check-up includes an electrocardiogram.")).toBeInTheDocument();
    });

    it("tags the human attendant with the author name", () => {
        build({
            id: "msg_3",
            direction: "out",
            origin: "human",
            author_name: "Leo Mendes",
        });

        expect(screen.getByText("Leo Mendes")).toBeInTheDocument();
        expect(screen.getByText("HUMAN ATTENDANT")).toBeInTheDocument();
    });

    it("links an attachment with the url the API returned", () => {
        build({
            attachments: [
                { id: "att_1", name: "exam.pdf", url: "https://files.example/exam.pdf" },
            ],
        });

        const link = screen.getByRole("link", { name: "exam.pdf" });
        expect(link).toHaveAttribute("href", "https://files.example/exam.pdf");
    });

    it("builds the download path from the attachment id", () => {
        build({ attachments: ["5b0f3c9e-9a71-4a4e-8f1a-0b0a8e6f2e11"] });

        const link = screen.getByRole("link", { name: "Attachment" });
        expect(link).toHaveAttribute(
            "href",
            "/admin/v1/orgs/org_1/conversations/conv_1/attachments/5b0f3c9e-9a71-4a4e-8f1a-0b0a8e6f2e11",
        );
    });

    it("shows a placeholder when the attachment has no url", () => {
        build({ attachments: [{ name: "no-url.png" }] });

        const item = screen.getByText(/no-url\.png/);
        expect(within(item).getByText(/Attachment unavailable/)).toBeInTheDocument();
        expect(screen.queryByRole("link")).toBeNull();
    });

    it("renders a system event as a centred divider", () => {
        render(
            <ul>
                <SystemEvent
                    message={message({
                        id: "sys_1",
                        role: "system",
                        text: "Bia transferred to Reception",
                        created_at: 1_700_000_120_000,
                    })}
                />
            </ul>,
        );

        expect(screen.getByText(/Bia transferred to Reception · \d{2}:\d{2}/)).toBeInTheDocument();
        expect(screen.getByRole("separator")).toBeInTheDocument();
    });

    it("marks the streaming assistant reply with a caret and the tool step", () => {
        render(
            <ul>
                <StreamingMessage agentName="Bia" tools={["buscar_produto"]} />
            </ul>,
        );

        expect(screen.getByText("AI ASSISTANT")).toBeInTheDocument();
        expect(screen.getByText("Using buscar_produto…")).toBeInTheDocument();
        expect(screen.getByText("Replying")).toBeInTheDocument();
        expect(screen.getByText("▌")).toBeInTheDocument();
    });
});

describe("conversation message avatars", () => {
    const versions = { contact: "contact-v1", account: "account-v1" };

    it("shows the contact photo only on incoming whatsapp messages", async () => {
        const server = avatarServer();
        const { container } = render(
            <ul>
                <ConversationMessage
                    message={message({ id: "msg_in" })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
                <ConversationMessage
                    message={message({
                        id: "msg_agent",
                        direction: "out",
                        role: "assistant",
                        origin: "agent",
                        author_name: "Bia",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
                <ConversationMessage
                    message={message({
                        id: "msg_human",
                        direction: "out",
                        role: "assistant",
                        origin: "human",
                        author_name: "Leo Mendes",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
                <ConversationMessage
                    message={message({
                        id: "msg_system",
                        role: "system",
                        origin: "human",
                        text: "Transferred",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
            </ul>,
        );

        await waitFor(() => {
            expect(
                container.querySelector(
                    'li[data-message-id="msg_in"] .poph-conv-msg__avatar img',
                ),
            ).not.toBeNull();
        });
        const incoming = container.querySelector(
            'li[data-message-id="msg_in"] .poph-conv-msg__avatar',
        ) as HTMLElement;
        expect(incoming.querySelector("img")?.getAttribute("src")).toBe("blob:avatar-1");
        expect(incoming.style.width).toBe("24px");
        expect(incoming.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-clients)",
        );
        for (const id of ["msg_agent", "msg_human", "msg_system"]) {
            const avatar = container.querySelector(
                `li[data-message-id="${id}"] .poph-conv-msg__avatar`,
            ) as HTMLElement;
            expect(avatar.querySelector("img")).toBeNull();
            expect(avatar.querySelector(".sofa-avatar__initials")).not.toBeNull();
        }
        const calls = server.callsFor("GET", "/conversations/conv_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("kind=contact&v=contact-v1");
        expect(calls[0]?.url).not.toMatch(/https?:|whatsapp|facebook|pps\.whatsapp\.net/i);
    });

    it("shows the account photo on device-origin messages with the members ring", async () => {
        const server = avatarServer();
        const { container } = build(
            {
                id: "msg_device",
                direction: "out",
                role: "assistant",
                origin: "device",
                author_name: "Marina Souza",
                text: "Sent from the phone",
            },
            { channel: "whatsapp", avatarVersions: versions },
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-msg__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-msg__avatar") as HTMLElement;
        expect(avatar.querySelector("img")?.getAttribute("src")).toBe("blob:avatar-1");
        expect(avatar.style.width).toBe("24px");
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
        const calls = server.callsFor("GET", "/conversations/conv_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("kind=account&v=account-v1");
    });

    it("never fetches for site conversations or group message heads", () => {
        const server = avatarServer();
        const site = render(
            buildMessage(
                { id: "msg_site", direction: "in" },
                { channel: "site", avatarVersions: versions },
            ),
        );
        expect(site.container.querySelector(".poph-conv-msg__avatar img")).toBeNull();

        const group = render(
            <ul>
                <ConversationMessage
                    message={message({ id: "msg_group_in", direction: "in" })}
                    orgId="org_1"
                    conversationId="conv_group"
                    clientName="Team"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={{ contact: null, account: null }}
                />
                <ConversationMessage
                    message={message({
                        id: "msg_group_device",
                        direction: "out",
                        role: "assistant",
                        origin: "device",
                        author_name: "Marina Souza",
                    })}
                    orgId="org_1"
                    conversationId="conv_group"
                    clientName="Team"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={{ contact: null, account: null }}
                />
            </ul>,
        );
        expect(group.container.querySelectorAll(".poph-conv-msg__avatar img")).toHaveLength(0);
        expect(
            group.container.querySelectorAll(".poph-conv-msg__avatar .sofa-avatar__initials"),
        ).toHaveLength(2);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
    });

    it("never fetches for operator or agent messages even when versions are present", () => {
        const server = avatarServer();
        const { container } = render(
            <ul>
                <ConversationMessage
                    message={message({
                        id: "msg_operator",
                        direction: "out",
                        role: "assistant",
                        origin: "human",
                        author_name: "Leo Mendes",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
                <ConversationMessage
                    message={message({
                        id: "msg_agent_two",
                        direction: "out",
                        role: "assistant",
                        origin: "agent",
                        author_name: "Bia",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    avatarVersions={versions}
                />
            </ul>,
        );
        expect(container.querySelectorAll(".poph-conv-msg__avatar img")).toHaveLength(0);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
    });
});
