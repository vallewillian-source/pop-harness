import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { ApiError } from "../../api/client";
import { setLocale } from "../../i18n";
import { common as ptBRCommon } from "../../i18n/pt-BR/common";
import { inbox as ptBRInbox } from "../../i18n/pt-BR/inbox";
import { internal as ptBRInternal } from "../../i18n/pt-BR/internal";
import {
    CONSOLE_MODE_STORAGE_KEY,
    ConversationSkeleton,
    InboxDenied,
    InboxError,
    InboxFeedBanner,
    InboxListSkeleton,
    InboxMineEmpty,
    InboxWelcome,
    InternalWelcome,
    ListNoResults,
} from "./InboxStates";

beforeEach(() => {
    window.localStorage.clear();
});

afterEach(() => {
    cleanup();
    window.localStorage.clear();
});

describe("inbox states", () => {
    it("renders the customer service welcome with the channels action and the owner hints", () => {
        const onSeeChannels = vi.fn();
        render(<InboxWelcome onSeeChannels={onSeeChannels} />);

        const status = screen.getByRole("status");
        expect(
            within(status).getByRole("heading", { name: "Customer conversations land here" }),
        ).toBeInTheDocument();
        expect(
            within(status).getByText(
                "When a customer sends a message, the conversation shows up in this list right away. None has arrived yet.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByRole("term")).not.toBeInTheDocument();
        fireEvent.mouseEnter(screen.getByRole("button", { name: "More information" }));
        const popover = screen.getByRole("dialog", { name: "Who is answering" });
        expect(within(popover).getAllByRole("term").map((term) => term.textContent)).toEqual([
            "With AI",
            "In queue",
            "With a person",
        ]);
        fireEvent.click(screen.getByRole("button", { name: "See channels" }));
        expect(onSeeChannels).toHaveBeenCalledTimes(1);
    });

    it("renders the customer service welcome without an action when none is given", () => {
        render(<InboxWelcome />);

        expect(screen.getByText("Customer conversations land here")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "See channels" })).not.toBeInTheDocument();
    });

    it("renders the mine empty state with the queue action", () => {
        const onSeeQueue = vi.fn();
        render(<InboxMineEmpty onSeeQueue={onSeeQueue} />);

        expect(screen.getByText("No conversation assigned to you")).toBeInTheDocument();
        expect(
            screen.getByText("Take a conversation from your department queue or wait for a new transfer."),
        ).toBeInTheDocument();
        expect(screen.queryByRole("term")).not.toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "See department queue" }));
        expect(onSeeQueue).toHaveBeenCalledTimes(1);
    });

    it("renders the internal welcome with the new conversation action and the kind hints", () => {
        const onStart = vi.fn();
        render(<InternalWelcome onStart={onStart} />);

        expect(screen.getByRole("heading", { name: "Talk with your team" })).toBeInTheDocument();
        fireEvent.focus(screen.getByRole("button", { name: "More information" }));
        const popover = screen.getByRole("dialog", { name: "Kinds of conversation" });
        expect(within(popover).getAllByRole("term").map((term) => term.textContent)).toEqual([
            "Direct",
            "Groups",
        ]);
        fireEvent.click(screen.getByRole("button", { name: "New conversation" }));
        expect(onStart).toHaveBeenCalledTimes(1);
    });

    it("renders the internal welcome without an action for a read-only member", () => {
        render(<InternalWelcome />);

        expect(screen.getByText("Talk with your team")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "New conversation" })).not.toBeInTheDocument();
    });

    it("renders the no results state with the clear action and no welcome hints", () => {
        const onClear = vi.fn();
        render(
            <ListNoResults
                title="No results"
                description="No conversation found for “ana”."
                clearLabel="Clear filters"
                onClear={onClear}
            />,
        );

        expect(screen.getByRole("region", { name: "No results" })).toHaveAttribute(
            "data-tone",
            "result",
        );
        expect(screen.getByText("No conversation found for “ana”.")).toBeInTheDocument();
        expect(screen.queryByRole("term")).not.toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
        expect(onClear).toHaveBeenCalledTimes(1);
    });

    it("translates both welcomes to pt-BR", () => {
        act(() => setLocale("pt-BR"));
        try {
            render(
                <>
                    <InboxWelcome onSeeChannels={vi.fn()} />
                    <InternalWelcome onStart={vi.fn()} />
                </>,
            );

            expect(screen.getByText(ptBRInbox.welcomeTitle)).toBeInTheDocument();
            expect(screen.getByRole("button", { name: ptBRInbox.welcomeAction })).toBeInTheDocument();
            const [inboxInfo, internalInfo] = screen.getAllByRole("button", {
                name: ptBRCommon.moreInfo,
            });
            fireEvent.mouseEnter(inboxInfo!);
            expect(screen.getByText(ptBRInbox.welcomeHintsTitle)).toBeInTheDocument();
            fireEvent.mouseEnter(internalInfo!);
            expect(screen.getByText(ptBRInternal.emptyTitle)).toBeInTheDocument();
            expect(
                screen.getByRole("button", { name: ptBRInternal.newConversation }),
            ).toBeInTheDocument();
            expect(screen.getByText(ptBRInternal.emptyHintsTitle)).toBeInTheDocument();
            expect(screen.queryByText("Customer conversations land here")).not.toBeInTheDocument();
        } finally {
            act(() => setLocale("en-US"));
        }
    });

    it("renders the denied state with the way back to the inbox", () => {
        const onBack = vi.fn();
        render(<InboxDenied onBack={onBack} />);

        expect(screen.getByText("You do not have access to this department")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Back to Inbox" }));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("hides the technical detail outside the advanced mode", () => {
        render(
            <InboxError
                error={new ApiError(500, "store", "the store failed")}
                onRetry={vi.fn()}
                onBack={vi.fn()}
            />,
        );

        expect(screen.getByText("Could not load the conversations")).toBeInTheDocument();
        expect(screen.queryByText(/the store failed/)).not.toBeInTheDocument();
    });

    it("shows the technical detail in the advanced mode", () => {
        window.localStorage.setItem(CONSOLE_MODE_STORAGE_KEY, "advanced");
        render(
            <InboxError
                error={new ApiError(500, "store", "the store failed")}
                onRetry={vi.fn()}
                onBack={vi.fn()}
            />,
        );

        expect(screen.getByText(/store · HTTP 500 · the store failed/)).toBeInTheDocument();
    });

    it("does not render the list skeleton before 300 ms, so quick loads never flash it", () => {
        vi.useFakeTimers();
        try {
            const { container, unmount } = render(<InboxListSkeleton />);
            expect(container.querySelector(".poph-inbox-skeleton")).toBeNull();
            act(() => {
                vi.advanceTimersByTime(299);
            });
            expect(container.querySelector(".poph-inbox-skeleton")).toBeNull();
            act(() => {
                vi.advanceTimersByTime(1);
            });
            expect(container.querySelector(".poph-inbox-skeleton")).not.toBeNull();
            unmount();
        } finally {
            vi.useRealTimers();
        }
    });

    it("matches the geometry of the conversation card in the list skeleton", () => {
        vi.useFakeTimers();
        const { container } = render(<InboxListSkeleton />);
        act(() => {
            vi.advanceTimersByTime(300);
        });
        vi.useRealTimers();
        const row = container.querySelector(".poph-inbox-skeleton__row");
        expect(row).not.toBeNull();
        const lines = row?.querySelectorAll(".sofa-skeleton__line") ?? [];
        expect(lines).toHaveLength(5);
        const sizes = Array.from(lines).map((line) => ({
            width: (line as HTMLElement).style.width,
            height: (line as HTMLElement).style.height,
        }));
        expect(sizes).toEqual([
            { width: "36px", height: "36px" },
            { width: "220px", height: "14px" },
            { width: "380px", height: "12px" },
            { width: "90px", height: "12px" },
            { width: "32px", height: "22px" },
        ]);
    });

    it("renders the conversation skeleton with a header and four alternating blocks", () => {
        const { container } = render(<ConversationSkeleton />);

        expect(container.querySelector(".poph-conv-skeleton__header")).not.toBeNull();
        const blocks = container.querySelectorAll(".poph-conv-skeleton__block");
        expect(blocks).toHaveLength(4);
        expect(blocks[0]).toHaveClass("poph-conv-skeleton__block--left");
        expect(blocks[1]).toHaveClass("poph-conv-skeleton__block--right");
        expect(blocks[2]).toHaveClass("poph-conv-skeleton__block--left");
        expect(blocks[3]).toHaveClass("poph-conv-skeleton__block--right");
    });

    it("renders the banner only while the feed is reconnecting", () => {
        const onReconnect = vi.fn();
        const { rerender } = render(
            <InboxFeedBanner status="retrying" onReconnect={onReconnect} />,
        );

        fireEvent.click(screen.getByRole("button", { name: "Reconnect now" }));
        expect(onReconnect).toHaveBeenCalledTimes(1);

        rerender(<InboxFeedBanner status="open" onReconnect={onReconnect} />);
        expect(screen.queryByRole("button", { name: "Reconnect now" })).not.toBeInTheDocument();
    });
});
