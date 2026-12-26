import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type {
    ConversationAttachmentJson,
    ConversationMessage as Message,
} from "../../api/conversation";
import { forceLocale } from "../../i18n";
import { catalogText } from "../../media/mediaText";
import { replyFixturesR, type ReplyResponseKind } from "../../replies/fixtures";
import { replySummary } from "../../replies/replySummary";
import { targetFromMessage } from "../../replies/replyTarget";
import type { MessageReply, ReplyFields, ReplySummaryContext, ReplyTarget } from "../../replies/types";
import {
    ConversationMessage,
    type MessageReactionControls,
    type ReplyMessage,
} from "./ConversationMessage";

function message(overrides: Partial<ReplyMessage> = {}): ReplyMessage {
    const base: Message = {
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
        reactions: [],
        reactions_revision: 1,
        can_react: true,
    };
    const fields: ReplyFields = {
        can_reply: true,
        reply: null,
    };
    return { ...base, ...fields, ...overrides };
}

function controls(overrides: Partial<MessageReactionControls> = {}): MessageReactionControls {
    return {
        onChoose: vi.fn(),
        onRetry: vi.fn(),
        error: null,
        pending: false,
        ...overrides,
    };
}

function responseAttachments(kind: ReplyResponseKind): ConversationAttachmentJson[] | null {
    switch (kind) {
        case "image":
            return [
                {
                    id: "att_1",
                    name: "photo.jpg",
                    mime: "image/jpeg",
                    size_bytes: 1024,
                    url: null,
                    media_state: "pending",
                    kind: "image",
                },
            ];
        case "video":
            return [
                {
                    id: "att_1",
                    name: "clip.mp4",
                    mime: "video/mp4",
                    size_bytes: 2048,
                    url: null,
                    media_state: "pending",
                    kind: "video",
                },
            ];
        case "voice":
            return [
                {
                    id: "att_1",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "failed",
                    kind: "audio",
                    voice: true,
                },
            ];
        case "audio":
            return [
                {
                    id: "att_1",
                    name: "song.mp3",
                    mime: "audio/mpeg",
                    size_bytes: 2048,
                    url: null,
                    media_state: "failed",
                    kind: "audio",
                },
            ];
        case "document":
            return [
                {
                    id: "att_1",
                    name: "doc.pdf",
                    mime: "application/pdf",
                    size_bytes: 2048,
                    url: null,
                    media_state: "failed",
                    kind: "document",
                },
            ];
        case "sticker":
            return [
                {
                    id: "att_1",
                    name: "sticker.webp",
                    mime: "image/webp",
                    size_bytes: 512,
                    url: null,
                    media_state: "failed",
                    kind: "sticker",
                },
            ];
        default:
            return null;
    }
}

function responseText(kind: ReplyResponseKind, caption: string | null): string | null {
    if (kind === "emoji") return "👍";
    if (kind === "image") return caption;
    if (kind === "video" || kind === "document") return caption;
    if (kind === "text") return "Sure, I will send it.";
    return caption;
}

type BuildOptions = {
    reactions?: MessageReactionControls | null;
    replyContext?: ReplySummaryContext;
    onReply?: (target: ReplyTarget) => void;
    onJump?: (reply: MessageReply) => void;
};

function build(overrides: Partial<ReplyMessage> = {}, options: BuildOptions = {}) {
    const reactionControls = options.reactions === undefined ? undefined : options.reactions;
    const view = render(
        <ul>
            <ConversationMessage
                message={message(overrides)}
                orgId="org_1"
                conversationId="conv_1"
                clientName="Ana Paula"
                agentName="Bia"
                actorName="Marina Souza"
                reactions={reactionControls ?? undefined}
                replyContext={options.replyContext}
                onReply={options.onReply}
                onJump={options.onJump}
            />
        </ul>,
    );
    return view;
}

function setClipboard(writeText: ReturnType<typeof vi.fn>) {
    Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: { writeText },
    });
}

afterEach(() => {
    Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: undefined,
    });
    vi.restoreAllMocks();
});

describe("response rules R", () => {
    beforeEach(() => {
        forceLocale("pt-BR");
    });

    it.each(replyFixturesR)("$rule $title", (fixture) => {
        const caption = fixture.responseKind === "image" ? "Caption" : null;
        const text = responseText(fixture.responseKind, caption);
        const reactions =
            fixture.hasReactions === true
                ? {
                      reactions: [
                          {
                              emoji: "❤️",
                              count: 1,
                              reactors: [
                                  {
                                      kind: "contact",
                                      name: "Ana Paula Ribeiro",
                                      operator_actor_id: null,
                                      operator_name: null,
                                      participant_number: null,
                                  },
                              ],
                          },
                      ],
                      reactions_revision: 2,
                  }
                : {};
        const { container } = build(
            {
                id: "msg_response",
                direction: fixture.responseKind === "voice" || fixture.responseKind === "sticker" || fixture.responseKind === "emoji" || fixture.rule === "R4" || fixture.rule === "R6" || fixture.rule === "R7" ? "in" : "out",
                origin: "human",
                author_name: "Marina Souza",
                text,
                attachments: responseAttachments(fixture.responseKind),
                reply: fixture.reply,
                ...reactions,
            },
            {
                reactions: controls(),
                replyContext: fixture.context,
                onReply: vi.fn(),
                onJump: vi.fn(),
            },
        );
        const card = container.querySelector(".poph-conv-msg__card") as HTMLElement;
        const quote = card.querySelector(".poph-reply-quote") as HTMLElement;
        expect(quote).not.toBeNull();
        const head = card.querySelector(".poph-conv-msg__head") as HTMLElement;
        expect(head.compareDocumentPosition(quote) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
        const content = card.querySelector(".poph-conv-msg__text, .poph-conv-msg__files, .poph-attachment-card");
        expect(content).not.toBeNull();
        expect(quote.compareDocumentPosition(content as Node) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

        const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
        const name = quote.querySelector(".poph-reply-quote__name");
        if (summary.name === null) {
            expect(name).toBeNull();
        } else {
            expect(name).toHaveTextContent(summary.name);
        }
        expect(quote.querySelector(".poph-reply-quote__line")?.textContent).toContain(
            summary.text,
        );
        if (fixture.hasReactions === true) {
            const pill = container.querySelector(".poph-reaction-pill") as HTMLElement;
            expect(pill).not.toBeNull();
            expect(card.contains(pill)).toBe(false);
            expect(quote.contains(pill)).toBe(false);
        }
    });
});

describe("conversation message reply delivery notice", () => {
    it("shows the E3 notice after the content only when delivery is skipped", () => {
        forceLocale("pt-BR");
        const reply = { ...replyFixturesR[0]!.reply, delivery: "skipped" as const };
        const skipped = build({ reply }, { reactions: controls(), onReply: vi.fn() });
        const notice = skipped.container.querySelector(".poph-reply-skipped") as HTMLElement;
        expect(notice).not.toBeNull();
        expect(notice.textContent).toBe(catalogText("pt-BR", "conversation.reply.notDelivered"));
        const quote = skipped.container.querySelector(".poph-reply-quote") as HTMLElement;
        expect(quote.contains(notice)).toBe(false);
        const card = skipped.container.querySelector(".poph-conv-msg__card") as HTMLElement;
        expect(card.lastElementChild).toBe(notice);
        expect(notice.compareDocumentPosition(quote) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
        skipped.unmount();

        const delivered = build({ reply: { ...reply, delivery: "sent" } }, { reactions: controls() });
        expect(delivered.container.querySelector(".poph-reply-skipped")).toBeNull();
    });
});

describe("conversation message reply actions", () => {
    it("opens the menu and emits the reply target without touching reactions", async () => {
        const user = userEvent.setup();
        const onReply = vi.fn();
        build(
            { id: "msg_reply_target", text: "Hello there", reply: null },
            { reactions: controls(), onReply },
        );
        const trigger = screen.getByRole("button", { name: "More message actions" });
        await user.click(trigger);
        const items = screen.getAllByRole("menuitem");
        expect(items.map((item) => item.textContent)).toEqual(["Reply", "React", "Copy text"]);
        const first = items[0];
        expect(first).toBeDefined();
        if (first === undefined) return;
        await user.click(first);
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(onReply).toHaveBeenCalledWith(
            targetFromMessage(message({ id: "msg_reply_target", text: "Hello there" }), {
                fallbackAuthorName: "Ana Paula",
            }),
        );
    });

    it("keeps the reply target author from the message side and author id", async () => {
        const user = userEvent.setup();
        const onReply = vi.fn();
        build(
            {
                id: "msg_out",
                direction: "out",
                origin: "human",
                author_id: "user_leo",
                author_name: "Leo",
                text: "On my way",
            },
            { reactions: controls(), onReply },
        );
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        await user.click(screen.getByRole("menuitem", { name: "Reply" }));
        expect(onReply).toHaveBeenCalledWith(
            expect.objectContaining({
                message_id: "msg_out",
                author: expect.objectContaining({
                    kind: "member",
                    id: "user_leo",
                    name: "Leo",
                }),
                kind: "text",
                text: "On my way",
            }),
        );
    });

    it("opens the quick reactions from the menu item", async () => {
        const user = userEvent.setup();
        build({}, { reactions: controls(), onReply: vi.fn() });
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        await user.click(screen.getByRole("menuitem", { name: "React" }));
        expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeInTheDocument();
    });

    it("copies the message text from the menu", async () => {
        const user = userEvent.setup();
        const writeText = vi.fn().mockResolvedValue(undefined);
        setClipboard(writeText);
        build({ text: "Copy me" }, { reactions: controls() });
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        await user.click(screen.getByRole("menuitem", { name: "Copy text" }));
        expect(writeText).toHaveBeenCalledWith("Copy me");
    });

    it("hides Reply when onReply is absent or can_reply is false", async () => {
        const user = userEvent.setup();
        const { unmount: unmountFirst } = build({ can_reply: true }, { reactions: controls() });
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        expect(screen.queryByRole("menuitem", { name: "Reply" })).toBeNull();
        fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
        unmountFirst();

        const { unmount } = build({ can_reply: false }, { reactions: controls(), onReply: vi.fn() });
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        expect(screen.queryByRole("menuitem", { name: "Reply" })).toBeNull();
        fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
        unmount();

        const legacy = build({ can_reply: undefined }, { reactions: controls(), onReply: vi.fn() });
        await user.click(screen.getByRole("button", { name: "More message actions" }));
        expect(screen.queryByRole("menuitem", { name: "Reply" })).toBeNull();
        legacy.unmount();
    });

    it("keeps the quote button emitting the jump for the whole reply", () => {
        const onJump = vi.fn();
        const fixture = replyFixturesR[0];
        expect(fixture).toBeDefined();
        if (fixture === undefined) return;
        const { container } = build(
            { reply: fixture.reply, can_reply: false },
            { reactions: controls(), onJump },
        );
        const quote = container.querySelector(".poph-reply-quote") as HTMLElement;
        fireEvent.click(quote);
        expect(onJump).toHaveBeenCalledWith(fixture.reply);
    });
});

describe("conversation message double click reply", () => {
    it("emits the reply target when the row space outside the bubble is double clicked", () => {
        const onReply = vi.fn();
        const { container } = build({}, { reactions: controls(), onReply });
        const row = container.querySelector(".poph-conv-msg") as HTMLElement;
        fireEvent.doubleClick(row);
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(onReply).toHaveBeenCalledWith(
            expect.objectContaining({ message_id: "msg_1", text: "What does the check-up cost?" }),
        );
        fireEvent.doubleClick(container.querySelector(".poph-conv-msg__row") as HTMLElement);
        expect(onReply).toHaveBeenCalledTimes(2);
    });

    it("does not reply when double clicking inside the bubble or its text", () => {
        const onReply = vi.fn();
        const { container } = build(
            { text: "Text inside the bubble" },
            { reactions: controls(), onReply },
        );
        const card = container.querySelector(".poph-conv-msg__card") as HTMLElement;
        fireEvent.doubleClick(card);
        fireEvent.doubleClick(screen.getByText("Text inside the bubble"));
        expect(onReply).not.toHaveBeenCalled();
    });

    it("does not reply on links, media, buttons or the quote block", () => {
        const onReply = vi.fn();
        const onJump = vi.fn();
        const fixture = replyFixturesR[1];
        expect(fixture).toBeDefined();
        if (fixture === undefined) return;
        const { container } = build(
            {
                text: "Open [the link](https://example.invalid/docs)",
                attachments: responseAttachments("image"),
                reply: fixture.reply,
            },
            { reactions: controls(), onReply, onJump },
        );
        fireEvent.doubleClick(screen.getByRole("link"));
        fireEvent.doubleClick(container.querySelector(".poph-conv-msg__card") as HTMLElement);
        fireEvent.doubleClick(screen.getByRole("button", { name: /More message actions/ }));
        fireEvent.doubleClick(container.querySelector(".poph-reply-quote") as HTMLElement);
        fireEvent.doubleClick(
            container.querySelector(".poph-conv-msg__files") as HTMLElement,
        );
        expect(onReply).not.toHaveBeenCalled();
    });

    it("does not reply when text is selected", () => {
        const onReply = vi.fn();
        const { container } = build({}, { reactions: controls(), onReply });
        const selectionSpy = vi
            .spyOn(window, "getSelection")
            .mockReturnValue({ toString: () => "selected words" } as Selection);
        fireEvent.doubleClick(container.querySelector(".poph-conv-msg") as HTMLElement);
        expect(onReply).not.toHaveBeenCalled();
        selectionSpy.mockRestore();
    });

    it("does not reply without onReply or reply permission", () => {
        const { container, unmount } = build({}, { reactions: controls() });
        fireEvent.doubleClick(container.querySelector(".poph-conv-msg") as HTMLElement);
        unmount();

        const onReply = vi.fn();
        const second = build({ can_reply: false }, { reactions: controls(), onReply });
        fireEvent.doubleClick(second.container.querySelector(".poph-conv-msg") as HTMLElement);
        expect(onReply).not.toHaveBeenCalled();
    });

    it("still opens quick reactions through the reaction trigger", async () => {
        const user = userEvent.setup();
        build({}, { reactions: controls(), onReply: vi.fn() });
        await user.click(screen.getByRole("button", { name: "React to Ana Paula's message" }));
        await waitFor(() =>
            expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeInTheDocument(),
        );
    });
});
