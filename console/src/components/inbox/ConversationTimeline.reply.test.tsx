import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import type { ConversationMessage as Message } from "../../api/conversation";
import { catalogText } from "../../media/mediaText";
import type { MessageReply, ReplyFields } from "../../replies/types";
import { ConversationTimeline } from "./ConversationTimeline";
import {
    MESSAGE_JUMP_CLASS,
    MESSAGE_JUMP_HIGHLIGHT_MS,
} from "./message/useMessageJump";

type TimelineMessage = Message & ReplyFields;

function baseMessage(overrides: Partial<TimelineMessage> = {}): TimelineMessage {
    return {
        id: "msg",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "Text",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000,
        can_react: false,
        ...overrides,
    };
}

function replyOf(overrides: Partial<MessageReply> = {}): MessageReply {
    return {
        message_id: "orig",
        state: "linked",
        author: {
            kind: "contact",
            id: null,
            name: "Ana Paula Ribeiro",
            participant_number: null,
        },
        kind: "text",
        text: "Original message",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
        ...overrides,
    };
}

const original = baseMessage({
    id: "orig",
    direction: "out",
    origin: "human",
    author_name: "Marina Souza",
    text: "Original message",
    created_at: 1_700_000_000_000,
});

function responseWith(reply: MessageReply, id = "resp"): TimelineMessage {
    return baseMessage({
        id,
        text: "Response text",
        created_at: 1_700_000_010_000,
        can_reply: true,
        reply,
    });
}

function build(messages: TimelineMessage[]) {
    const view = render(
        <ConversationTimeline
            orgId="org_1"
            conversationId="conv_1"
            messages={messages}
            loading={false}
            error={null}
            onRetry={vi.fn()}
            hasMore={false}
            loadingMore={false}
            onLoadMore={vi.fn()}
            unread={0}
            unreadMarker={null}
            viewerId="user_marina"
            channel="whatsapp"
            streaming={null}
            names={{ client: "Ana Paula Ribeiro", agent: "Bia", actor: "Marina Souza" }}
        />,
    );
    return view;
}

function quoteOf(container: HTMLElement): HTMLElement {
    const quote = container.querySelector(".poph-reply-quote") as HTMLElement | null;
    if (quote === null) throw new Error("quote not found");
    return quote;
}

afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
});

describe("message jump", () => {
    it("scrolls to the original, focuses and highlights it for 1.6 seconds", () => {
        vi.useFakeTimers();
        const scrollSpy = vi.spyOn(Element.prototype, "scrollIntoView");
        const { container } = build([original, responseWith(replyOf())]);
        const target = container.querySelector('li[data-message-id="orig"]') as HTMLElement;

        fireEvent.click(quoteOf(container));
        expect(scrollSpy).toHaveBeenCalledWith({ block: "center", behavior: "smooth" });
        expect(target).toHaveFocus();
        expect(target.classList.contains(MESSAGE_JUMP_CLASS)).toBe(true);

        act(() => {
            vi.advanceTimersByTime(MESSAGE_JUMP_HIGHLIGHT_MS - 1);
        });
        expect(target.classList.contains(MESSAGE_JUMP_CLASS)).toBe(true);
        act(() => {
            vi.advanceTimersByTime(1);
        });
        expect(target.classList.contains(MESSAGE_JUMP_CLASS)).toBe(false);
    });

    it("uses instant scroll without animation under reduced motion", () => {
        const scrollSpy = vi.spyOn(Element.prototype, "scrollIntoView");
        vi.stubGlobal(
            "matchMedia",
            vi.fn().mockReturnValue({ matches: true } as MediaQueryList),
        );
        const { container } = build([original, responseWith(replyOf())]);
        fireEvent.click(quoteOf(container));
        expect(scrollSpy).toHaveBeenCalledWith({ block: "center", behavior: "auto" });
        vi.unstubAllGlobals();
    });

    it.each([
        ["missing", "conversation.reply.missing"],
        ["other_conversation", "conversation.reply.otherConversation"],
        ["other_chat", "conversation.reply.otherChat"],
    ] as const)("shows the %s notice when the original cannot be opened", (state, key) => {
        const { container } = build([
            responseWith(replyOf({ message_id: null, state })),
        ]);
        fireEvent.click(quoteOf(container));
        expect(screen.getByRole("status")).toHaveTextContent(catalogText("en-US", key));
    });

    it("shows the missing notice when the linked original is not loaded", () => {
        const { container } = build([responseWith(replyOf({ message_id: "ghost" }))]);
        fireEvent.click(quoteOf(container));
        expect(screen.getByRole("status")).toHaveTextContent(
            catalogText("en-US", "conversation.reply.missing"),
        );
    });

    it("clears the notice after the notice timeout", () => {
        vi.useFakeTimers();
        const { container } = build([
            responseWith(replyOf({ message_id: null, state: "missing" })),
        ]);
        fireEvent.click(quoteOf(container));
        expect(screen.getByRole("status")).toBeInTheDocument();
        act(() => {
            vi.advanceTimersByTime(2600);
        });
        expect(screen.queryByRole("status")).toBeNull();
    });

    it("interrupts auto-scroll while jumping and resumes after the reader scrolls back", () => {
        vi.useFakeTimers();
        const { container, rerender } = build([original, responseWith(replyOf())]);
        const scroller = container.querySelector(".poph-conv-scroll") as HTMLElement;
        let scrollTopValue = 0;
        Object.defineProperty(scroller, "scrollHeight", {
            configurable: true,
            get: () => 1000,
        });
        Object.defineProperty(scroller, "clientHeight", {
            configurable: true,
            get: () => 400,
        });
        Object.defineProperty(scroller, "scrollTop", {
            configurable: true,
            get: () => scrollTopValue,
            set: (value: number) => {
                scrollTopValue = value;
            },
        });
        scrollTopValue = 600;

        fireEvent.click(quoteOf(container));
        const rerenderWith = (messages: TimelineMessage[]) =>
            rerender(
                <ConversationTimeline
                    orgId="org_1"
                    conversationId="conv_1"
                    messages={messages}
                    loading={false}
                    error={null}
                    onRetry={vi.fn()}
                    hasMore={false}
                    loadingMore={false}
                    onLoadMore={vi.fn()}
                    unread={0}
                    unreadMarker={null}
                    viewerId="user_marina"
                    channel="whatsapp"
                    streaming={null}
                    names={{
                        client: "Ana Paula Ribeiro",
                        agent: "Bia",
                        actor: "Marina Souza",
                    }}
                />,
            );

        const appended = baseMessage({
            id: "new_1",
            text: "New message",
            created_at: 1_700_000_020_000,
        });
        rerenderWith([original, responseWith(replyOf()), appended]);
        expect(scrollTopValue).toBe(600);

        act(() => {
            vi.advanceTimersByTime(MESSAGE_JUMP_HIGHLIGHT_MS);
        });
        const appendedAgain = baseMessage({
            id: "new_2",
            text: "Another message",
            created_at: 1_700_000_030_000,
        });
        rerenderWith([original, responseWith(replyOf()), appended, appendedAgain]);
        expect(scrollTopValue).toBe(600);

        fireEvent.scroll(scroller);
        const newest = baseMessage({
            id: "new_3",
            text: "Newest message",
            created_at: 1_700_000_040_000,
        });
        rerenderWith([original, responseWith(replyOf()), appended, appendedAgain, newest]);
        expect(scrollTopValue).toBe(1000);
    });

    it("passes the viewer and personal line context to the reply block", () => {
        const accountQuote = replyOf({
            author: { kind: "account", id: null, name: null, participant_number: null },
            kind: "document",
            text: null,
            file_name: "contract.pdf",
        });
        const memberQuote = replyOf({
            author: {
                kind: "member",
                id: "user_marina",
                name: "Marina Souza",
                participant_number: null,
            },
            text: "Original message",
        });
        const timeline = (messages: TimelineMessage[], ownerLine: boolean) => (
            <ConversationTimeline
                orgId="org_1"
                conversationId="conv_1"
                messages={messages}
                loading={false}
                error={null}
                onRetry={vi.fn()}
                hasMore={false}
                loadingMore={false}
                onLoadMore={vi.fn()}
                unread={0}
                unreadMarker={null}
                viewerId="user_marina"
                channel="whatsapp"
                streaming={null}
                names={{ client: "Ana Paula Ribeiro", agent: "Bia", actor: "Marina Souza" }}
                isOwnerPersonalLine={ownerLine}
            />
        );
        const { container, rerender } = render(
            timeline([original, responseWith(accountQuote)], true),
        );
        expect(quoteOf(container).querySelector(".poph-reply-quote__name")).toHaveTextContent(
            catalogText("en-US", "conversation.reply.youDevice"),
        );
        rerender(timeline([original, responseWith(accountQuote)], false));
        expect(quoteOf(container).querySelector(".poph-reply-quote__name")).toHaveTextContent(
            catalogText("en-US", "conversation.reply.device"),
        );
        rerender(timeline([original, responseWith(memberQuote)], false));
        expect(quoteOf(container).querySelector(".poph-reply-quote__name")).toHaveTextContent(
            catalogText("en-US", "conversation.reply.you"),
        );
    });

    it("starts jumping when a late linked reply arrives without changing the block", () => {
        const scrollSpy = vi.spyOn(Element.prototype, "scrollIntoView");
        const missing = responseWith(replyOf({ message_id: null, state: "missing" }));
        const { container, rerender } = build([missing]);
        const quoteBefore = quoteOf(container);
        const textBefore = quoteBefore.textContent;

        fireEvent.click(quoteBefore);
        expect(screen.getByRole("status")).toBeInTheDocument();

        const linked = responseWith(replyOf({ message_id: "orig", state: "linked" }));
        rerender(
            <ConversationTimeline
                orgId="org_1"
                conversationId="conv_1"
                messages={[original, linked]}
                loading={false}
                error={null}
                onRetry={vi.fn()}
                hasMore={false}
                loadingMore={false}
                onLoadMore={vi.fn()}
                unread={0}
                unreadMarker={null}
                viewerId="user_marina"
                channel="whatsapp"
                streaming={null}
                names={{ client: "Ana Paula Ribeiro", agent: "Bia", actor: "Marina Souza" }}
            />,
        );
        const quoteAfter = quoteOf(container);
        expect(quoteAfter.textContent).toBe(textBefore);
        expect(quoteAfter.className).toBe(quoteBefore.className);

        fireEvent.click(quoteAfter);
        expect(screen.queryByRole("status")).toBeNull();
        expect(scrollSpy).toHaveBeenCalled();
        const target = container.querySelector('li[data-message-id="orig"]') as HTMLElement;
        expect(target.classList.contains(MESSAGE_JUMP_CLASS)).toBe(true);
        expect(target).toHaveFocus();
    });

});
