import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReplyTarget } from "../../replies/types";
import { ReplyBanner } from "./ReplyBanner";

function target(overrides: Partial<ReplyTarget> = {}): ReplyTarget {
    return {
        message_id: "msg_origin",
        author: {
            kind: "contact",
            id: null,
            name: "Ana Paula Ribeiro",
            participant_number: null,
        },
        kind: "text",
        text: "Is this the one?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        ...overrides,
    };
}

describe("reply banner", () => {
    it("renders the quote block with two lines, announces the target and cancels", async () => {
        const onCancel = vi.fn();
        const { container } = render(
            <ReplyBanner target={target()} onCancel={onCancel} />,
        );

        const banner = screen.getByRole("group", {
            name: "Replying to Ana Paula Ribeiro",
        });
        expect(banner).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent(
            "Replying to Ana Paula Ribeiro",
        );
        expect(container.querySelector(".poph-reply-quote")).not.toBeNull();
        expect(container.querySelector(".poph-reply-quote--interactive")).toBeNull();
        const line = container.querySelector(".poph-reply-quote__line") as HTMLElement;
        expect(line.style.getPropertyValue("--poph-reply-lines")).toBe("2");
        expect(screen.getByText("Is this the one?")).toBeInTheDocument();

        await userEvent.setup().click(
            screen.getByRole("button", { name: "Cancel reply" }),
        );
        expect(onCancel).toHaveBeenCalledTimes(1);
    });

    it("uses the session member name when the cited message belongs to the viewer", () => {
        render(
            <ReplyBanner
                target={target({
                    author: {
                        kind: "member",
                        id: "user_marina",
                        name: "Marina Souza",
                        participant_number: null,
                    },
                })}
                context={{ currentMemberId: "user_marina" }}
                onCancel={vi.fn()}
            />,
        );

        expect(
            screen.getByRole("group", { name: "Replying to You" }),
        ).toBeInTheDocument();
        expect(screen.getByText("You")).toBeInTheDocument();
    });
});
