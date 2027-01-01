import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { InboxConvItem } from "./InboxConvItem";

const NOW = Date.now();
const ACTOR = "actor_marina";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        agent: { id: "agent_1", name: "Bia" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: { text: "Hello there", at: NOW - 60_000, origin: "client", author_name: null },
        unread: 0,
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
    clearPeopleCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function peopleServer(people: Array<{ actor_id: string; display_name: string }> = []) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/members", {
            status: 200,
            body: {
                items: [
                    {
                        department_id: "dep_1",
                        actor_ids: people.map((person) => person.actor_id),
                        actors: people,
                    },
                ],
                next_cursor: null,
            },
        })
        .install();
}

type ItemOptions = {
    selected?: boolean;
    typing?: boolean;
    onAssume?: (conversation: InboxConversation) => void;
    viaNumber?: string;
};

function renderItem(item: InboxConversation, options: ItemOptions = {}) {
    return render(
        <MemoryRouter>
            <ul>
                <InboxConvItem
                    conversation={item}
                    actorId={ACTOR}
                    actorName="Marina Souza"
                    departmentName="Reception"
                    now={NOW}
                    selected={options.selected}
                    typing={options.typing}
                    viaNumber={options.viaNumber}
                    onAssume={options.onAssume}
                />
            </ul>
        </MemoryRouter>,
    );
}

describe("InboxConvItem", () => {
    it("shows the neutral Personal tag after the name on a personal conversation", () => {
        const { container } = renderItem(
            conversation({
                personal: true,
                client_name: "Juliana Prado",
                last_message: {
                    text: "Sure, see you tomorrow.",
                    at: NOW - 60_000,
                    origin: "human",
                    author_name: "Marina Souza",
                },
            }),
        );

        const name = container.querySelector(".poph-conv-item__name");
        const tag = screen.getByRole("note", {
            name: "Personal conversation: only you see it",
        });
        expect(tag).toHaveClass("poph-conv-item__personal");
        expect(tag.previousElementSibling).toBe(name);
        expect(within(tag).getByText("Personal")).toBeInTheDocument();
        expect(tag.querySelector(".sofa-tag")).toHaveClass("poph-personal-tag__chip");
    });

    it("shows no Personal tag on a company conversation", () => {
        renderItem(conversation());
        expect(screen.queryByText("Personal")).toBeNull();
    });

    it("shows the AI owner with the agent name, preview author and typing indicator", () => {
        const { container } = renderItem(
            conversation({
                last_message: {
                    text: "How can I help?",
                    at: NOW - 30_000,
                    origin: "agent",
                    author_name: "Bia",
                },
            }),
            { typing: true },
        );

        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "With Bia (AI) · WhatsApp · Reception",
        );
        expect(screen.getByText("Bia is typing…")).toBeInTheDocument();
        expect(container.querySelector(".poph-conv-item__badge--ai")).not.toBeNull();
        expect(container.querySelector(".poph-conv-item--ai")).not.toBeNull();
    });

    it("shows the AI author in the preview when nobody is typing", () => {
        renderItem(
            conversation({
                last_message: {
                    text: "How can I help?",
                    at: NOW - 120_000,
                    origin: "agent",
                    author_name: "Bia",
                },
            }),
        );

        expect(screen.getByText("Bia:")).toBeInTheDocument();
        expect(screen.getByText("How can I help?")).toBeInTheDocument();
        expect(screen.getByText("2 min")).toBeInTheDocument();
    });

    it("shows the phone as the preview author for a device last message", () => {
        renderItem(
            conversation({
                status: "transferred",
                last_message: {
                    text: "Answered from the phone",
                    at: NOW - 30_000,
                    origin: "device",
                    author_name: "Marina Souza",
                },
            }),
        );

        expect(screen.getByText("Via device:")).toBeInTheDocument();
        expect(screen.getByText("Answered from the phone")).toBeInTheDocument();
        expect(screen.queryByText("You:")).toBeNull();
    });

    it("shows no assistant in the preview and owner line without an assistant", () => {
        const { container } = renderItem(
            conversation({
                agent_id: null,
                agent_name: "Bia",
                agent: { id: "agent_hidden", name: "Bia" },
                last_message: {
                    text: "How can I help?",
                    at: NOW - 30_000,
                    origin: "agent",
                    author_name: "Bia",
                },
            }),
        );

        expect(screen.getByText("No assistant:")).toBeInTheDocument();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "No assistant · WhatsApp · Reception",
        );
        expect(screen.queryByText(/Bia/)).toBeNull();
        expect(container.querySelector(".poph-conv-item__badge--ai")).toBeNull();
        const avatar = container.querySelector(".poph-conv-item__avatar") as HTMLElement;
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(true);
        expect(avatar.querySelector("img")).toBeNull();
    });

    it("uses the no-assistant label for typing and the owner line when no agent exists", () => {
        const { container } = renderItem(
            conversation({
                agent_id: null,
                agent_name: "Bia",
                agent: { id: "agent_hidden", name: "Bia" },
            }),
            { typing: true },
        );

        expect(screen.getByText("No assistant is typing…")).toBeInTheDocument();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "No assistant · WhatsApp · Reception",
        );
        expect(container.querySelector(".poph-conv-item__badge--ai")).toBeNull();
    });

    it("shows the member WhatsApp label instead of no assistant for a member line", async () => {
        peopleServer([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        const { container } = renderItem(
            conversation({
                agent_id: null,
                channel_owner_actor_id: "user:alice",
                agent_name: "Bia",
                agent: { id: "agent_hidden", name: "Bia" },
                last_message: {
                    text: "How can I help?",
                    at: NOW - 30_000,
                    origin: "agent",
                    author_name: "Bia",
                },
            }),
            { typing: true },
        );

        expect(
            await screen.findByText("Alice Prado's WhatsApp is typing…"),
        ).toBeInTheDocument();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "Alice Prado's WhatsApp · WhatsApp · Reception",
        );
        expect(screen.queryByText(/No assistant/)).toBeNull();
        expect(container.querySelector(".poph-conv-item__badge--ai")).toBeNull();
    });

    it("shows the member WhatsApp label as the last message author", async () => {
        peopleServer([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        renderItem(
            conversation({
                agent_id: null,
                channel_owner_actor_id: "user:alice",
                agent_name: null,
                last_message: {
                    text: "How can I help?",
                    at: NOW - 30_000,
                    origin: "agent",
                    author_name: "Bia",
                },
            }),
        );

        expect(await screen.findByText("Alice Prado's WhatsApp:")).toBeInTheDocument();
        expect(screen.getByText("How can I help?")).toBeInTheDocument();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "Alice Prado's WhatsApp · WhatsApp · Reception",
        );
        expect(screen.queryByText(/No assistant/)).toBeNull();
    });

    it("keeps the human owner grammar and via number on an assigned member line", async () => {
        peopleServer([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        const { container } = renderItem(
            conversation({
                agent_id: null,
                channel_owner_actor_id: "user:alice",
                agent_name: null,
                status: "transferred",
                owner_type: "human",
                assignee_id: "user:alice",
                assignee: { id: "user:alice", name: "Alice Prado" },
                last_message: {
                    text: "Sure, I can help.",
                    at: NOW - 30_000,
                    origin: "human",
                    author_name: "Alice Prado",
                },
            }),
            { viaNumber: "+55 (21) 97390-0086" },
        );

        await waitFor(() => {
            expect(screen.getByRole("link")).toHaveAttribute(
                "title",
                "With Alice Prado · WhatsApp · via +55 (21) 97390-0086 · Reception",
            );
        });
        expect(screen.getByText("via +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("Alice Prado's WhatsApp")).toHaveClass(
            "poph-conv-item__member",
        );
        expect(screen.queryByText(/No assistant/)).toBeNull();
        expect(container.querySelector(".poph-conv-item__badge--human")).not.toBeNull();
    });

    it("falls back to the actor id when the member person is unknown", async () => {
        const server = peopleServer([
            { actor_id: "user:alice", display_name: "Alice Prado" },
        ]);
        renderItem(
            conversation({
                agent_id: null,
                channel_owner_actor_id: "user:ghost.ops",
                agent_name: null,
            }),
        );

        await waitFor(() => {
            expect(server.callsFor("GET", "/members")).toHaveLength(1);
        });
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "ghost.ops's WhatsApp · WhatsApp · Reception",
        );
        expect(screen.queryByText(/No assistant/)).toBeNull();
    });

    it("falls back to the actor id when the people request fails", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 500,
                body: { code: "internal", message: "members unavailable" },
            })
            .install();
        renderItem(
            conversation({
                agent_id: null,
                channel_owner_actor_id: "user:ghost",
                agent_name: null,
            }),
        );

        await waitFor(() => {
            expect(server.callsFor("GET", "/members")).toHaveLength(1);
        });
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "ghost's WhatsApp · WhatsApp · Reception",
        );
        expect(screen.queryByText(/No assistant/)).toBeNull();
    });

    it("shows the queue state with the waiting time", () => {
        const { container } = renderItem(
            conversation({
                status: "transferred",
                assignee_id: null,
                transferred_at: NOW - 5 * 60_000,
                owner_type: "queue",
            }),
        );

        expect(screen.getByText("5 min")).toBeInTheDocument();
        expect(screen.getByRole("link").getAttribute("title")).toMatch(/^Waiting 5 min/);
        expect(container.querySelector(".poph-conv-item__wait")).not.toBeNull();
        expect(container.querySelector(".poph-conv-item__badge")).toBeNull();
        expect(container.querySelector(".poph-conv-item--queue")).not.toBeNull();
    });

    it("shows your own and another attendant's human states", () => {
        const { container, rerender } = renderItem(
            conversation({
                status: "transferred",
                assignee_id: ACTOR,
                assignee: { id: ACTOR, name: "Marina Souza" },
                transferred_at: NOW - 60_000,
            }),
        );

        expect(screen.getByRole("link").getAttribute("title")).toMatch(/^With you/);
        expect(container.querySelector(".poph-conv-item__badge--mine")).not.toBeNull();
        expect(container.querySelector(".poph-conv-item--mine")).not.toBeNull();

        rerender(
            <MemoryRouter>
                <ul>
                    <InboxConvItem
                        conversation={conversation({
                            assignee_id: "actor_leo",
                            assignee: { id: "actor_leo", name: "Leo Mendes" },
                        })}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        now={NOW}
                    />
                </ul>
            </MemoryRouter>,
        );

        expect(screen.getByRole("link").getAttribute("title")).toMatch(/^With Leo Mendes/);
        expect(container.querySelector(".poph-conv-item__badge--human")).not.toBeNull();
    });

    it("shows the closed state mute with who closed it", () => {
        const { container } = renderItem(
            conversation({ status: "closed", closed_by_name: "Marina Souza" }),
        );

        expect(screen.getByRole("link").getAttribute("title")).toMatch(/^Closed · Marina Souza/);
        expect(container.querySelector(".poph-conv-item__badge--closed")).not.toBeNull();
        expect(container.querySelector(".poph-conv-item--closed")).not.toBeNull();
    });

    it("uses the amber unread chip only when the conversation is yours", () => {
        const { container, rerender } = renderItem(conversation({ unread: 2 }));
        expect(container.querySelector(".poph-conv-item__unread--attention")).toBeNull();

        rerender(
            <MemoryRouter>
                <ul>
                    <InboxConvItem
                        conversation={conversation({
                            unread: 3,
                            assignee_id: ACTOR,
                            assignee: { id: ACTOR, name: "Marina Souza" },
                        })}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        now={NOW}
                    />
                </ul>
            </MemoryRouter>,
        );
        expect(container.querySelector(".poph-conv-item__unread--attention")).not.toBeNull();
    });

    it("marks the selected row and takes a queued conversation from the hover action", async () => {
        const user = userEvent.setup();
        const assume = vi.fn();
        const { container } = renderItem(
            conversation({
                status: "transferred",
                owner_type: "queue",
                transferred_at: NOW - 120_000,
            }),
            { selected: true, onAssume: assume },
        );

        const row = container.querySelector(".poph-conv-item__row");
        expect(row).toHaveAttribute("aria-current", "page");
        expect(container.querySelector(".poph-conv-item--selected")).not.toBeNull();

        await user.click(screen.getByRole("button", { name: "Take over" }));

        expect(assume).toHaveBeenCalledTimes(1);
        expect(assume.mock.calls[0]?.[0]).toMatchObject({ id: "conv_1" });
    });

    it("reports a right-click with its point and suppresses the native menu only when handled", () => {
        const onContextMenu = vi.fn(() => true);
        const { container } = render(
            <MemoryRouter>
                <ul>
                    <InboxConvItem
                        conversation={conversation()}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        now={NOW}
                        onContextMenu={onContextMenu}
                    />
                </ul>
            </MemoryRouter>,
        );
        const row = container.querySelector(".poph-conv-item") as HTMLElement;
        const handled = fireEvent.contextMenu(row, { clientX: 140, clientY: 220 });
        expect(handled).toBe(false);
        expect(onContextMenu).toHaveBeenCalledTimes(1);
        const call = onContextMenu.mock.calls[0] as unknown[];
        expect(call[0]).toMatchObject({ id: "conv_1" });
        expect(call[1]).toEqual({ x: 140, y: 220 });
        expect(call[2]).toBe(row);
    });

    it("leaves the native menu alone when no context menu handler is given", () => {
        const { container } = renderItem(conversation());
        const row = container.querySelector(".poph-conv-item") as HTMLElement;
        expect(fireEvent.contextMenu(row, { clientX: 10, clientY: 10 })).toBe(true);
    });
});

function avatarServer() {
    return new FakeServer()
        .respond("GET", "/avatar", (call) => ({
            status: 200,
            text: call.url.includes("v=v2") ? "second" : "first",
            headers: {
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
                etag: call.url.includes("v=v2") ? '"v2"' : '"v1"',
            },
        }))
        .install();
}

describe("InboxConvItem avatars", () => {
    it("shows the contact picture from the avatar route as a plain 32px avatar without a ring", async () => {
        const server = avatarServer();
        const { container } = renderItem(
            conversation({
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: "v1",
            }),
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-item__avatar") as HTMLElement;
        const image = avatar.querySelector("img") as HTMLImageElement;
        expect(image.getAttribute("src")).toBe("blob:avatar-1");
        expect(image).toHaveAttribute("alt", "");
        expect(avatar.style.width).toBe("32px");
        expect(avatar.style.height).toBe("32px");
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(true);
        const calls = server.callsFor("GET", "/conversations/conv_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("kind=contact&v=v1");
        expect(calls[0]?.headers.authorization).toBe("Bearer poph_test_token");
        expect(calls[0]?.url).not.toMatch(/https?:|whatsapp|facebook|pps\.whatsapp\.net/i);
    });

    it("deduplicates one fetch across 20 list rows of the same contact and uses the group picture", async () => {
        const server = avatarServer();
        const item = conversation({
            integration_id: "int_1",
            external_peer: "120363000000000000@g.us",
            client_name: "Reception Team",
            avatar_version: "group-v1",
        });
        const { container } = render(
            <MemoryRouter>
                <ul>
                    {Array.from({ length: 20 }, (_, index) => (
                        <InboxConvItem
                            key={index}
                            conversation={item}
                            actorId={ACTOR}
                            actorName="Marina Souza"
                            now={NOW}
                        />
                    ))}
                </ul>
            </MemoryRouter>,
        );
        await waitFor(() => {
            expect(container.querySelectorAll(".poph-conv-item__avatar img")).toHaveLength(20);
        });
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(server.callsFor("GET", "/avatar")[0]?.url).toContain("kind=contact&v=group-v1");
    });

    it("never fetches for site or internal conversations", () => {
        const server = avatarServer();
        const { container } = render(
            <MemoryRouter>
                <ul>
                    <InboxConvItem
                        conversation={conversation({
                            id: "conv_site",
                            channel: "site",
                            integration_id: "int_1",
                            external_peer: "site-peer",
                            avatar_version: "v1",
                        })}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        now={NOW}
                    />
                    <InboxConvItem
                        conversation={conversation({
                            id: "conv_internal",
                            channel: "internal",
                            integration_id: "int_1",
                            external_peer: "internal-peer",
                            avatar_version: "v1",
                        })}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        now={NOW}
                    />
                </ul>
            </MemoryRouter>,
        );
        expect(container.querySelectorAll(".poph-conv-item__avatar img")).toHaveLength(0);
        expect(container.querySelectorAll(".sofa-avatar__initials")).toHaveLength(2);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
    });

    it("swaps the picture when the version changes and returns to initials when it is cleared", async () => {
        const server = avatarServer();
        const { container, rerender } = renderItem(
            conversation({
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: "v1",
            }),
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__avatar img")?.getAttribute("src")).toBe(
                "blob:avatar-1",
            );
        });

        const mount = (version: string | null) => (
            <MemoryRouter>
                <ul>
                    <InboxConvItem
                        conversation={conversation({
                            integration_id: "int_1",
                            external_peer: "5511000000000",
                            avatar_version: version,
                        })}
                        actorId={ACTOR}
                        actorName="Marina Souza"
                        departmentName="Reception"
                        now={NOW}
                    />
                </ul>
            </MemoryRouter>
        );
        rerender(mount("v2"));
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__avatar img")?.getAttribute("src")).toBe(
                "blob:avatar-2",
            );
        });
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);

        rerender(mount(null));
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__avatar img")).toBeNull();
        });
        expect(container.querySelector(".sofa-avatar__initials")?.textContent).toBe("AP");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });
});

describe("InboxConvItem via number", () => {
    it("shows via number in the subtitle and the accessible description", () => {
        renderItem(
            conversation({
                integration_id: "int_1",
                external_peer: "5511999990000",
                last_message: null,
            }),
            { viaNumber: "+55 (21) 97390-0086" },
        );

        expect(screen.getByText("via +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "With Bia (AI) · WhatsApp · via +55 (21) 97390-0086 · Reception",
        );
    });

    it("omits the via line without a number", () => {
        renderItem(conversation(), {});
        expect(screen.queryByText(/via \+55/)).toBeNull();
        expect(screen.getByRole("link")).toHaveAttribute(
            "title",
            "With Bia (AI) · WhatsApp · Reception",
        );
    });
});

describe("InboxConvItem media preview", () => {
    it("describes audio media with its duration when there is no text", () => {
        renderItem(
            conversation({
                last_message: {
                    text: "",
                    at: NOW - 30_000,
                    origin: "client",
                    author_name: null,
                    media: { kind: "audio", duration_ms: 42_000, name: "voice.ogg", transcription: null },
                },
            }),
        );
        expect(screen.getByText("Audio 0:42")).toBeInTheDocument();
    });

    it("shows the transcription preview when the caption is empty", () => {
        renderItem(
            conversation({
                last_message: {
                    text: "",
                    at: NOW - 30_000,
                    origin: "client",
                    author_name: null,
                    media: {
                        kind: "audio",
                        duration_ms: 42_000,
                        name: "voice.ogg",
                        transcription: "I need a receipt",
                    },
                },
            }),
        );
        expect(screen.getByText("I need a receipt")).toBeInTheDocument();
    });

    it("describes image, sticker and document media", () => {
        const { unmount } = renderItem(
            conversation({
                last_message: {
                    text: "",
                    at: NOW - 30_000,
                    origin: "client",
                    author_name: null,
                    media: { kind: "image" },
                },
            }),
        );
        expect(screen.getByText("Photo")).toBeInTheDocument();
        unmount();

        renderItem(
            conversation({
                last_message: {
                    text: "",
                    at: NOW - 30_000,
                    origin: "client",
                    author_name: null,
                    media: { kind: "document", name: "report.pdf" },
                },
            }),
        );
        expect(screen.getByText("Document: report.pdf")).toBeInTheDocument();
    });

    it("keeps the summary fallback when there is neither text nor media", () => {
        renderItem(
            conversation({
                summary: "Check-up values",
                last_message: {
                    text: "",
                    at: NOW - 30_000,
                    origin: "client",
                    author_name: null,
                    media: null,
                },
            }),
        );
        expect(screen.getByText("Check-up values")).toBeInTheDocument();
    });
});
