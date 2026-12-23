import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { clearAvatarCache } from "../../api/avatars";
import {
    patchAgentAvatars,
    patchConversationAgentAvatar,
    type InboxConversation,
} from "../../api/inbox";
import { setToken } from "../../api/client";
import type { ConversationMessage as Message } from "../../api/conversation";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
import { forceLocale } from "../../i18n";
import { UNSUPPORTED_HISTORY_TEXTS, catalogText } from "../../media/mediaText";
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
    clearAgentAvatarCache();
    clearAttachmentSources();
    setToken("poph_test_token");
});

afterEach(() => {
    document.body.style.overflow = "";
    clearAvatarCache();
    clearAgentAvatarCache();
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
    actorName?: string;
    agentId?: string;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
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
                actorName={options.actorName ?? "Marina Souza"}
                channel={options.channel}
                avatarVersions={options.avatarVersions}
                agentId={options.agentId}
                agentAvatarVersion={options.agentAvatarVersion}
                agentAvatarBorderColor={options.agentAvatarBorderColor}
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

    it("names a device message after the phone instead of the viewer", () => {
        build(
            {
                id: "msg_device_name",
                direction: "out",
                origin: "device",
                author_name: "Marina Souza",
                text: "Sent from the phone",
            },
            { actorName: "Marina Souza" },
        );

        expect(screen.getByText("Via device")).toBeInTheDocument();
        expect(screen.queryByText("Marina Souza")).toBeNull();
        expect(screen.getByText("HUMAN ATTENDANT")).toBeInTheDocument();
    });

    it("shows the profile name when the author name is the actor id", () => {
        build(
            {
                id: "msg_4",
                direction: "out",
                origin: "human",
                author_id: "user:usr_local_owner",
                author_name: "usr_local_owner",
            },
            { actorName: "Owner Local" },
        );

        expect(screen.getByText("Owner Local")).toBeInTheDocument();
        expect(screen.queryByText("usr_local_owner")).not.toBeInTheDocument();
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

    it("shows an image preview button that opens the blob in an in-page modal", async () => {
        const server = attachmentServer("image");
        const openSpy = vi.spyOn(window, "open").mockImplementation(() => null);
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

        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        expect(trigger.tagName).toBe("BUTTON");
        expect(trigger).not.toHaveAttribute("target");
        expect(trigger).toHaveAttribute("aria-haspopup", "dialog");
        expect(screen.queryByRole("link")).toBeNull();
        expect(container.querySelector('a[target="_blank"]')).toBeNull();

        const previewImage = within(trigger).getByRole("img", { name: "exam.png" });
        const previewSrc = previewImage.getAttribute("src");
        expect(previewSrc).toMatch(/^blob:/);
        expect(container.querySelector(".poph-conv-msg__preview")).not.toBeNull();
        expect(screen.getByText("exam.png")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download" })).toBeInTheDocument();

        const user = userEvent.setup();
        await user.click(trigger);

        const dialog = screen.getByRole("dialog", { name: "Image preview: exam.png" });
        expect(dialog).toHaveAttribute("aria-modal", "true");
        const modalImage = within(dialog).getByRole("img", { name: "exam.png" });
        expect(modalImage.getAttribute("src")).toBe(previewSrc);
        expect(within(dialog).getByRole("heading", { name: "exam.png" })).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", { name: "Close image exam.png" }),
        ).toBeInTheDocument();
        expect(document.querySelector('[role="dialog"] a[target="_blank"]')).toBeNull();
        expect(window.open).not.toHaveBeenCalled();
        expect(server.callsFor("GET", "/conversations/conv_1/attachments/att_img")).toHaveLength(
            1,
        );
        expect(document.body.style.overflow).toBe("hidden");
        expect(document.activeElement).toBe(
            within(dialog).getByRole("button", { name: "Close image exam.png" }),
        );

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("");
        await waitFor(() => expect(trigger).toHaveFocus());
        expect(openSpy).not.toHaveBeenCalled();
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
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        const image = within(trigger).getByRole("img", { name: "exam.png" });
        expect(image.getAttribute("src")).toMatch(/^blob:/);
        expect(screen.queryByRole("link")).toBeNull();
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
        expect(screen.queryByRole("button", { name: /Open image/ })).toBeNull();
        expect(screen.queryByRole("dialog")).toBeNull();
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
        expect(screen.queryByRole("button", { name: /Open image/ })).toBeNull();
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(screen.getByText("exam.png")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
    });
});

describe("conversation message image preview modal", () => {
    function imageAttachment(id: string, name: string) {
        return {
            id,
            name,
            mime: "image/png",
            size_bytes: 2048,
            url: null,
        };
    }

    function imageServer() {
        return new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/", () => ({
                status: 200,
                text: "image-bytes",
                headers: { "content-type": "image/png" },
            }))
            .install();
    }

    it("closes with the close button, Escape and the backdrop, but not on image or header", async () => {
        imageServer();
        build({ attachments: [imageAttachment("att_img", "exam.png")] });
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });

        await user.click(trigger);
        let dialog = screen.getByRole("dialog", { name: "Image preview: exam.png" });
        await user.click(within(dialog).getByRole("img", { name: "exam.png" }));
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        await user.click(within(dialog).getByRole("heading", { name: "exam.png" }));
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "Close image exam.png" }));
        expect(screen.queryByRole("dialog")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());

        await user.click(trigger);
        dialog = screen.getByRole("dialog", { name: "Image preview: exam.png" });
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());

        await user.click(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        const backdrop = document.querySelector(".poph-image-preview") as HTMLElement;
        fireEvent.click(backdrop);
        expect(screen.queryByRole("dialog")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
        expect(document.body.style.overflow).toBe("");
    });

    it("traps focus in the dialog and locks and restores the body scroll", async () => {
        imageServer();
        document.body.style.overflow = "scroll";
        build({ attachments: [imageAttachment("att_img", "exam.png")] });
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        trigger.focus();
        await user.keyboard("{Enter}");
        const dialog = screen.getByRole("dialog", { name: "Image preview: exam.png" });
        const close = within(dialog).getByRole("button", { name: "Close image exam.png" });
        expect(close).toHaveFocus();
        expect(document.body.style.overflow).toBe("hidden");

        await user.tab();
        expect(close).toHaveFocus();
        await user.tab({ shift: true });
        expect(close).toHaveFocus();
        trigger.focus();
        fireEvent.keyDown(document, { key: "Tab" });
        expect(close).toHaveFocus();

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("scroll");
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("opens from the keyboard with Enter and Space", async () => {
        imageServer();
        build({ attachments: [imageAttachment("att_img", "exam.png")] });
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        trigger.focus();
        await user.keyboard("{Enter}");
        expect(screen.getByRole("dialog", { name: "Image preview: exam.png" })).toBeInTheDocument();
        await user.keyboard("{Escape}");
        await waitFor(() => expect(trigger).toHaveFocus());
        await user.keyboard(" ");
        expect(screen.getByRole("dialog", { name: "Image preview: exam.png" })).toBeInTheDocument();
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("closes when the organization changes and restores the body scroll", async () => {
        imageServer();
        const view = render(
            <ul>
                <ConversationMessage
                    message={message({ attachments: [imageAttachment("att_img", "exam.png")] })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                />
            </ul>,
        );
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        await user.click(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(document.body.style.overflow).toBe("hidden");

        view.rerender(
            <ul>
                <ConversationMessage
                    message={message({ attachments: [imageAttachment("att_img", "exam.png")] })}
                    orgId="org_2"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                />
            </ul>,
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(document.body.style.overflow).toBe("");
    });

    it("closes when the conversation changes and restores the body scroll", async () => {
        imageServer();
        const view = render(
            <ul>
                <ConversationMessage
                    message={message({ attachments: [imageAttachment("att_img", "exam.png")] })}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                />
            </ul>,
        );
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        await user.click(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();

        view.rerender(
            <ul>
                <ConversationMessage
                    message={message({ attachments: [imageAttachment("att_img", "exam.png")] })}
                    orgId="org_1"
                    conversationId="conv_2"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                />
            </ul>,
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(document.body.style.overflow).toBe("");
    });

    it("closes the dialog and restores scroll when the message unmounts", async () => {
        imageServer();
        const view = build({ attachments: [imageAttachment("att_img", "exam.png")] });
        const user = userEvent.setup();
        const trigger = await screen.findByRole("button", {
            name: "Open image exam.png at full size",
        });
        await user.click(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(document.body.style.overflow).toBe("hidden");

        view.unmount();
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("");
    });

    it("keeps only one modal active at a time", async () => {
        imageServer();
        build({
            attachments: [
                imageAttachment("att_one", "first.png"),
                imageAttachment("att_two", "second.png"),
            ],
        });
        const user = userEvent.setup();
        const first = await screen.findByRole("button", {
            name: "Open image first.png at full size",
        });
        const second = screen.getByRole("button", {
            name: "Open image second.png at full size",
        });
        const firstSrc = within(first)
            .getByRole("img", { name: "first.png" })
            .getAttribute("src");
        const secondSrc = within(second)
            .getByRole("img", { name: "second.png" })
            .getAttribute("src");

        await user.click(first);
        let dialog = screen.getByRole("dialog", { name: "Image preview: first.png" });
        expect(
            within(dialog).getByRole("img", { name: "first.png" }).getAttribute("src"),
        ).toBe(firstSrc);

        fireEvent.click(second);
        await waitFor(() =>
            expect(
                screen.getByRole("dialog", { name: "Image preview: second.png" }),
            ).toBeInTheDocument(),
        );
        expect(document.querySelectorAll('[role="dialog"]')).toHaveLength(1);
        dialog = screen.getByRole("dialog", { name: "Image preview: second.png" });
        expect(
            within(dialog).getByRole("img", { name: "second.png" }).getAttribute("src"),
        ).toBe(secondSrc);
        expect(
            within(dialog).getByRole("button", { name: "Close image second.png" }),
        ).toHaveFocus();
        expect(document.body.style.overflow).toBe("hidden");

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("");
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
            msg_agent: "var(--poph-agent-ring-blue)",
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

describe("agent avatar on conversation messages", () => {
    function agentServer() {
        return new FakeServer()
            .respond("GET", "/agents/agent_1/avatar", {
                status: 200,
                text: "agent-image-bytes",
                headers: {
                    "content-type": "image/png",
                    "cache-control": "private, max-age=60",
                    etag: '"agent-v1"',
                },
            })
            .install();
    }

    it("shows the custom agent photo with the chosen ring on agent messages", async () => {
        const server = agentServer();
        const { container } = build(
            {
                id: "msg_agent_photo",
                direction: "out",
                role: "assistant",
                origin: "agent",
                text: "Here is the answer.",
            },
            {
                agentId: "agent_1",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            },
        );

        await waitFor(() => {
            expect(container.querySelector(".poph-conv-msg__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-msg__avatar") as HTMLElement;
        expect(avatar.querySelector("img")?.getAttribute("src")).toMatch(/^blob:/);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-teal)",
        );
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(false);
        const calls = server.callsFor("GET", "/agents/agent_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("/agents/agent_1/avatar?v=ver_1");
    });

    it("keeps the members ring and no fetch on human messages even with agent props", async () => {
        const server = agentServer();
        const { container } = build(
            {
                id: "msg_human_ring",
                direction: "out",
                role: "assistant",
                origin: "human",
                author_name: "Leo Mendes",
            },
            {
                agentId: "agent_1",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            },
        );

        const avatar = container.querySelector(".poph-conv-msg__avatar") as HTMLElement;
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(false);
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
        await waitFor(() => {
            expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
        });
    });

    it("shows the custom agent photo with the chosen ring while streaming", async () => {
        const server = agentServer();
        const { container } = render(
            <ul>
                <StreamingMessage
                    agentName="Bia"
                    tools={[]}
                    orgId="org_1"
                    agentId="agent_1"
                    agentAvatarVersion="ver_1"
                    agentAvatarBorderColor="amber"
                />
            </ul>,
        );

        await waitFor(() => {
            expect(container.querySelector(".poph-conv-msg__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-msg__avatar") as HTMLElement;
        expect(avatar.querySelector("img")?.getAttribute("src")).toMatch(/^blob:/);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-amber)",
        );
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(1);
    });

    it("falls back to initials with the default blue ring while streaming without a photo", () => {
        const { container } = render(
            <ul>
                <StreamingMessage agentName="Bia" tools={[]} />
            </ul>,
        );
        const avatar = container.querySelector(".poph-conv-msg__avatar") as HTMLElement;
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.querySelector(".sofa-avatar__initials")).not.toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-blue)",
        );
    });
});

describe("agent avatar conversation patching", () => {
    function inboxConversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
        return {
            id: "conv_1",
            org_id: "org_1",
            agent_id: "agent_1",
            channel: "site",
            status: "open",
            external_peer: null,
            summary: null,
            target_department_id: null,
            assignee_id: null,
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            last_message_at: null,
            ...overrides,
        };
    }

    it("patches only the conversations of the matching agent", () => {
        const mine = inboxConversation({ id: "conv_mine" });
        const other = inboxConversation({ id: "conv_other", agent_id: "agent_2" });
        const items = [mine, other];

        const patched = patchAgentAvatars(items, "agent_1", "ver_9", "rose");

        expect(patched).not.toBe(items);
        expect(patched[0]).not.toBe(mine);
        expect(patched[0]?.agent_avatar_version).toBe("ver_9");
        expect(patched[0]?.agent_avatar_border_color).toBe("rose");
        expect(patched[1]).toBe(other);
    });

    it("keeps the same references when nothing changes or no conversation matches", () => {
        const current = inboxConversation({
            agent_avatar_version: "ver_9",
            agent_avatar_border_color: "rose",
        });
        const items = [current];

        expect(patchAgentAvatars(items, "agent_1", "ver_9", "rose")).toBe(items);
        expect(patchAgentAvatars(items, "agent_missing", "ver_1", "blue")).toBe(items);
        expect(patchConversationAgentAvatar(current, "ver_9", "rose")).toBe(current);
    });

    it("clears the version and color when the agent photo is removed", () => {
        const current = inboxConversation({
            agent_avatar_version: "ver_9",
            agent_avatar_border_color: "rose",
        });

        const cleared = patchConversationAgentAvatar(current, null, "amber");

        expect(cleared.agent_avatar_version).toBeNull();
        expect(cleared.agent_avatar_border_color).toBe("amber");
    });
});

describe("conversation message media states", () => {
    function mediaServer(contentType = "application/octet-stream") {
        return new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/", {
                status: 200,
                text: "media-bytes",
                headers: { "content-type": contentType },
            })
            .install();
    }

    it("translates the legacy unsupported text sentences for the reader", () => {
        forceLocale("pt-BR");
        build({ text: UNSUPPORTED_HISTORY_TEXTS.audio });
        expect(
            screen.getByText(catalogText("pt-BR", "conversation.media.unsupported.audio")),
        ).toBeInTheDocument();
        forceLocale("en-US");
    });

    it("renders a pending download card without a download button", () => {
        build({
            attachments: [
                {
                    id: "att_pending",
                    name: "large.pdf",
                    mime: "application/pdf",
                    size_bytes: 0,
                    url: null,
                    media_state: "pending",
                    kind: "document",
                },
            ],
        });
        expect(screen.getByRole("group", { name: "Downloading file…" })).toHaveAttribute(
            "aria-busy",
            "true",
        );
        expect(screen.getByText("large.pdf")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
        expect(document.querySelector(".poph-attachment-card--pending")).not.toBeNull();
    });

    it("renders a failed download card with the reason", () => {
        build({
            attachments: [
                {
                    id: "att_failed",
                    name: "clip.mp4",
                    mime: "video/mp4",
                    size_bytes: 2048,
                    url: null,
                    media_state: "failed",
                    media_reason: "too_large",
                    kind: "video",
                },
            ],
        });
        expect(screen.getByText("Could not download the file")).toBeInTheDocument();
        expect(screen.getByText("The file is over the 100 MB limit")).toBeInTheDocument();
        expect(document.querySelector(".poph-attachment-card--failed")).not.toBeNull();
        expect(screen.queryByRole("button")).toBeNull();
    });

    it("renders a dangerous file card with only the download action", () => {
        build({
            attachments: [
                {
                    id: "att_dangerous",
                    name: "setup.exe",
                    mime: "application/octet-stream",
                    size_bytes: 4096,
                    url: null,
                    media_state: "ready",
                    kind: "document",
                    dangerous: true,
                },
            ],
        });
        expect(screen.getByText("This file type can be dangerous")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: /Open image/ })).toBeNull();
        expect(screen.queryByRole("img")).toBeNull();
        expect(document.querySelector(".poph-attachment-card--dangerous")).not.toBeNull();
    });

    it("does not play a dangerous audio attachment", () => {
        build({
            attachments: [
                {
                    id: "att_dangerous_audio",
                    name: "call.mp3",
                    mime: "audio/mpeg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "ready",
                    kind: "audio",
                    dangerous: true,
                },
            ],
        });
        expect(screen.getByText("This file type can be dangerous")).toBeInTheDocument();
        expect(screen.queryByRole("slider")).toBeNull();
        expect(document.querySelector("audio")).toBeNull();
    });

    it("shows a sticker as a small image", async () => {
        mediaServer("image/webp");
        build({
            attachments: [
                {
                    id: "att_sticker",
                    name: "sticker.webp",
                    mime: "image/webp",
                    size_bytes: 1024,
                    url: null,
                    media_state: "ready",
                    kind: "sticker",
                },
            ],
        });
        const trigger = await screen.findByRole("button", {
            name: "Open image sticker.webp at full size",
        });
        const image = within(trigger).getByRole("img", { name: "sticker.webp" });
        expect(image.className).toBe("poph-conv-msg__sticker-image");
        expect(image.getAttribute("src")).toMatch(/^blob:/);
        expect(document.querySelector(".poph-conv-msg__file--sticker")).not.toBeNull();
        expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
    });

    it("renders an audio attachment with the custom player", () => {
        mediaServer("audio/ogg");
        vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("maybe");
        vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
        vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
        build({
            attachments: [
                {
                    id: "att_voice",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "ready",
                    kind: "audio",
                    voice: true,
                    duration_ms: 42000,
                    transcription_status: "ok",
                    transcription_text: "A short voice note",
                },
            ],
        });
        expect(screen.getByRole("group", { name: "Voice message" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Play" })).toBeInTheDocument();
        expect(screen.getByRole("slider", { name: "Audio progress" })).toBeInTheDocument();
        expect(screen.getByText("A short voice note")).toBeInTheDocument();
        expect(screen.getByText("0:00 of 0:42")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
    });

    it("renders a pending audio inside the player with the downloading state", () => {
        build({
            attachments: [
                {
                    id: "att_pending_audio",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 0,
                    url: null,
                    media_state: "pending",
                    kind: "audio",
                },
            ],
        });
        expect(screen.getByText("Downloading")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Downloading" })).toBeDisabled();
        expect(document.querySelector(".poph-attachment-card--pending")).toBeNull();
    });

    it("keeps legacy attachments without the new contract fields working", () => {
        mediaServer("image/png");
        build({
            attachments: [
                {
                    id: "att_legacy",
                    name: "old.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                },
            ],
        });
        expect(screen.getByText("old.png")).toBeInTheDocument();
        expect(screen.getByText("2 KB")).toBeInTheDocument();
    });
});
