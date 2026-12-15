import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { ConversationMessage as Message } from "../../api/conversation";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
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
    clearAttachmentSources();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearAttachmentSources();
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

    it("renders the attachment card and download action for non-image files", async () => {
        let status = 404;
        const server = new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_pdf", () => {
                if (status === 200) {
                    return {
                        status: 200,
                        text: "pdf-bytes",
                        headers: { "content-type": "application/pdf" },
                    };
                }
                return { status: 404, body: { code: "not_found", message: "missing" } };
            })
            .install();
        build({
            attachments: [
                {
                    id: "att_pdf",
                    name: "exam.pdf",
                    mime: "application/pdf",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });

        expect(await screen.findByText("File unavailable")).toBeInTheDocument();
        expect(screen.getByText("exam.pdf")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();

        status = 200;
        screen.getByRole("button", { name: "Try again" }).click();
        expect(await screen.findByRole("button", { name: "Download" })).toBeEnabled();
        await waitFor(() => expect(server.callsFor("GET", "/attachments/att_pdf")).toHaveLength(2));
    });

    it("shows an unavailable card without a fetch when the attachment has no id", () => {
        build({
            attachments: [
                { id: "", name: "no-url.png", mime: "image/png", size_bytes: 120, url: null },
            ],
        });

        expect(screen.getByText("no-url.png")).toBeInTheDocument();
        expect(screen.getByText("File unavailable")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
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

describe("conversation message attachments", () => {
    function attachmentServer(kind: "image" | "document" | "error" = "image") {
        return new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/", () => {
                if (kind === "error") {
                    return { status: 404, body: { code: "not_found", message: "missing" } };
                }
                return {
                    status: 200,
                    text: kind === "image" ? "image-bytes" : "document-bytes",
                    headers: {
                        "content-type":
                            kind === "image" ? "image/png" : "application/pdf",
                    },
                };
            })
            .install();
    }

    it("shows an image preview that opens the blob in a new tab", async () => {
        attachmentServer("image");
        const { container } = build({
            attachments: [
                {
                    id: "att_img",
                    name: "exam.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });

        const link = await screen.findByRole("link", {
            name: "Open image exam.png at full size",
        });
        expect(link.getAttribute("href")).toMatch(/^blob:/);
        expect(link).toHaveAttribute("target", "_blank");
        expect(link.getAttribute("rel")).toContain("noopener");
        expect(link.getAttribute("rel")).toContain("noreferrer");

        const image = within(link).getByRole("img", { name: "exam.png" });
        expect(image.getAttribute("src")).toBe(link.getAttribute("href"));
        expect(container.querySelector(".poph-conv-msg__preview")).not.toBeNull();
        expect(screen.getByText("exam.png")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download" })).toBeInTheDocument();
    });

    it("reserves the image box with a skeleton until the attachment is near the viewport", () => {
        class SilentObserver {
            observe(): void {}
            unobserve(): void {}
            disconnect(): void {}
        }
        vi.stubGlobal("IntersectionObserver", SilentObserver);
        const server = attachmentServer("image");
        const { container } = build({
            attachments: [
                {
                    id: "att_img",
                    name: "exam.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });

        const loading = container.querySelector(".poph-conv-msg__preview--loading");
        expect(loading).not.toBeNull();
        expect(loading?.getAttribute("aria-busy")).toBe("true");
        expect(screen.getByText("Loading image exam.png")).toBeInTheDocument();
        expect(server.callsFor("GET", "/attachments/att_img")).toHaveLength(0);
    });

    it("skeletonizes the image box while loading and retries on failure", async () => {
        let fail = true;
        new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_img", () => {
                if (fail) return { status: 404, body: { code: "not_found", message: "missing" } };
                return {
                    status: 200,
                    text: "image-bytes",
                    headers: { "content-type": "image/png" },
                };
            })
            .install();
        const view = build({
            attachments: [
                {
                    id: "att_img",
                    name: "exam.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });

        await waitFor(() => {
            expect(view.container.querySelector(".poph-conv-msg__preview--error")).not.toBeNull();
        });
        expect(screen.getByRole("alert")).toHaveTextContent("File unavailable");
        expect(screen.getByText("exam.png")).toBeInTheDocument();

        fail = false;
        screen.getByRole("button", { name: "Try again" }).click();
        const link = await screen.findByRole("link", {
            name: "Open image exam.png at full size",
        });
        expect(link.getAttribute("href")).toMatch(/^blob:/);
    });

    it("uses the card for a PDF even when its name looks like an image", async () => {
        attachmentServer("document");
        build({
            attachments: [
                {
                    id: "att_doc",
                    name: "photo.png",
                    mime: "application/pdf",
                    size_bytes: 4096,
                    url: null,
                },
            ],
        });

        expect(await screen.findByRole("button", { name: "Download" })).toBeEnabled();
        expect(screen.queryByRole("link")).toBeNull();
        expect(screen.queryByRole("img")).toBeNull();
        expect(screen.getByText("photo.png")).toBeInTheDocument();
        expect(screen.getByText("4 KB")).toBeInTheDocument();
    });

    it("shows an unavailable image preview with retry and keeps the name and size", async () => {
        attachmentServer("error");
        const { container } = build({
            attachments: [
                {
                    id: "att_missing",
                    name: "exam.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });

        await waitFor(() => {
            expect(container.querySelector(".poph-conv-msg__preview--error")).not.toBeNull();
        });
        expect(screen.getByRole("alert")).toHaveTextContent("File unavailable");
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(screen.getByText("exam.png")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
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
        expect(incoming.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(incoming.classList.contains("poph-avatar--plain")).toBe(true);
        const rings: Record<string, string> = {
            msg_agent: "var(--pop-identity-agents)",
            msg_human: "var(--pop-identity-members)",
            msg_system: "var(--pop-identity-members)",
        };
        for (const id of ["msg_agent", "msg_human", "msg_system"]) {
            const avatar = container.querySelector(
                `li[data-message-id="${id}"] .poph-conv-msg__avatar`,
            ) as HTMLElement;
            expect(avatar.querySelector("img")).toBeNull();
            expect(avatar.querySelector(".sofa-avatar__initials")).not.toBeNull();
            expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(rings[id]);
            expect(avatar.classList.contains("poph-avatar--plain")).toBe(false);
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
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(false);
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
        expect(
            site.container.querySelector(".poph-conv-msg__avatar")?.classList.contains("poph-avatar--plain"),
        ).toBe(true);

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
        const groupIncoming = group.container.querySelector(
            'li[data-message-id="msg_group_in"] .poph-conv-msg__avatar',
        ) as HTMLElement;
        const groupDevice = group.container.querySelector(
            'li[data-message-id="msg_group_device"] .poph-conv-msg__avatar',
        ) as HTMLElement;
        expect(groupIncoming.classList.contains("poph-avatar--plain")).toBe(true);
        expect(groupIncoming.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(groupDevice.classList.contains("poph-avatar--plain")).toBe(false);
        expect(groupDevice.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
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
