import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { ApiError } from "../../api/client";
import {
    CONSOLE_MODE_STORAGE_KEY,
    ConversationSkeleton,
    InboxDenied,
    InboxEmpty,
    InboxError,
    InboxFeedBanner,
    InboxListSkeleton,
} from "./InboxStates";

beforeEach(() => {
    window.localStorage.clear();
});

afterEach(() => {
    cleanup();
    window.localStorage.clear();
});

describe("inbox states", () => {
    it("renders the mine empty variant with the queue action", () => {
        const onAction = vi.fn();
        render(<InboxEmpty variant="mine" onAction={onAction} />);

        expect(screen.getByText("No conversation assigned to you")).toBeInTheDocument();
        expect(
            screen.getByText("Take a conversation from your department queue or wait for a new transfer."),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "See department queue" }));
        expect(onAction).toHaveBeenCalledTimes(1);
    });

    it("renders the filtered empty variant with the clear action", () => {
        const onAction = vi.fn();
        render(<InboxEmpty variant="filtered" onAction={onAction} />);

        expect(screen.getByText("No conversation found")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
        expect(onAction).toHaveBeenCalledTimes(1);
    });

    it("renders the internal empty variant without a conversation action", () => {
        render(<InboxEmpty variant="internal" />);

        expect(screen.getByText("No internal conversation yet")).toBeInTheDocument();
        expect(
            screen.getByText("Start a direct or group conversation with your team."),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button")).not.toBeInTheDocument();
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

    it("matches the geometry of the conversation card in the list skeleton", () => {
        const { container } = render(<InboxListSkeleton />);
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
