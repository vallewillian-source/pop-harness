import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ConversationMessage as Message } from "../../api/conversation";
import { ConversationMessage, LONG_PRESS_MS, type MessageReactionControls } from "./ConversationMessage";

const account = {
    kind: "account",
    name: null,
    operator_actor_id: "user_1",
    operator_name: "Marina Souza",
    participant_number: null,
};
const contact = {
    kind: "contact",
    name: "Ana Paula",
    operator_actor_id: null,
    operator_name: null,
    participant_number: null,
};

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
        reactions: [],
        reactions_revision: 1,
        can_react: true,
        ...overrides,
    };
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

function build(overrides: Partial<Message> = {}, reactionControls: MessageReactionControls = controls()) {
    return render(
        <ul>
            <ConversationMessage
                message={message(overrides)}
                orgId="org_1"
                conversationId="conv_1"
                clientName="Ana Paula"
                agentName="Bia"
                actorName="Marina Souza"
                reactions={reactionControls}
            />
        </ul>,
    );
}

afterEach(() => {
    vi.useRealTimers();
});

describe("conversation message reactions", () => {
    it("opens the quick bar from the trigger and chooses an emoji", async () => {
        const reactionControls = controls();
        build({}, reactionControls);

        const trigger = screen.getByRole("button", { name: "React to Ana Paula's message" });
        expect(trigger).toHaveAttribute("aria-expanded", "false");
        await userEvent.setup().click(trigger);

        expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeInTheDocument();
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        await userEvent.setup().click(screen.getByRole("button", { name: "👍" }));
        expect(reactionControls.onChoose).toHaveBeenCalledWith("msg_1", "👍");
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("marks the current choice and opens the full picker from the plus option", async () => {
        const reactionControls = controls();
        build(
            {
                reactions: [
                    { emoji: "❤️", count: 2, reactors: [contact, account] },
                ],
            },
            reactionControls,
        );

        await userEvent.setup().click(
            screen.getByRole("button", { name: "React to Ana Paula's message" }),
        );
        expect(screen.getByRole("button", { name: "❤️" })).toHaveAttribute("aria-pressed", "true");

        await userEvent.setup().click(screen.getByRole("button", { name: "More reactions" }));
        expect(await screen.findByRole("searchbox", { name: "Search emoji" })).toBeInTheDocument();
    });

    it("moves in the quick bar with arrows and returns focus on Escape", async () => {
        build();
        const trigger = screen.getByRole("button", { name: "React to Ana Paula's message" });
        await userEvent.setup().click(trigger);

        const first = screen.getByRole("button", { name: "👍" });
        await waitFor(() => expect(first).toHaveFocus());
        fireEvent.keyDown(first, { key: "ArrowRight" });
        expect(screen.getByRole("button", { name: "❤️" })).toHaveFocus();
        fireEvent.keyDown(screen.getByRole("button", { name: "❤️" }), { key: "End" });
        expect(screen.getByRole("button", { name: "More reactions" })).toHaveFocus();

        fireEvent.keyDown(screen.getByRole("button", { name: "More reactions" }), {
            key: "Escape",
        });
        expect(screen.queryByRole("toolbar")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("opens the sheet from the pill with authors and the account remove row", async () => {
        const reactionControls = controls();
        build(
            {
                reactions: [
                    { emoji: "👍", count: 2, reactors: [contact, account] },
                    { emoji: "❤️", count: 1, reactors: [contact] },
                ],
                reactions_revision: 3,
            },
            reactionControls,
        );

        const pill = screen.getByRole("button", { name: /3 reactions: 👍 2, ❤️ 1\. Open reactions/ });
        await userEvent.setup().click(pill);

        expect(await screen.findByText("You (by Marina Souza)")).toBeInTheDocument();
        expect(screen.getByRole("tab", { name: "All" })).toBeInTheDocument();
        expect(screen.getByText(/Tap to remove your reaction/)).toBeInTheDocument();
        const rows = Array.from(document.querySelectorAll(".poph-reaction-sheet__row"));
        const contactRow = rows.find((row) => row.textContent?.includes("Ana Paula")) as HTMLElement;
        const accountRow = rows.find((row) =>
            row.textContent?.includes("You (by Marina Souza)"),
        ) as HTMLElement;
        const contactAvatarRow = contactRow.querySelector(".sofa-avatar") as HTMLElement;
        const accountAvatarRow = accountRow.querySelector(".sofa-avatar") as HTMLElement;
        expect(contactAvatarRow.classList.contains("poph-avatar--plain")).toBe(true);
        expect(contactAvatarRow.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(accountAvatarRow.classList.contains("poph-avatar--plain")).toBe(false);
        expect(accountAvatarRow.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );

        await userEvent.setup().click(screen.getByRole("button", { name: "Remove your reaction" }));
        expect(reactionControls.onChoose).toHaveBeenCalledWith("msg_1", "👍");
    });

    it("shows group participants plain in the sheet and keeps the account ring", async () => {
        const participant = {
            kind: "participant",
            name: null,
            operator_actor_id: null,
            operator_name: null,
            participant_number: 2,
        };
        build(
            {
                reactions: [
                    { emoji: "👍", count: 2, reactors: [participant, account] },
                ],
                reactions_revision: 2,
            },
            controls(),
        );

        await userEvent.setup().click(screen.getByRole("button", { name: /2 reactions: 👍 2/ }));
        expect(await screen.findByText("Participant 2")).toBeInTheDocument();
        const rows = Array.from(document.querySelectorAll(".poph-reaction-sheet__row"));
        const participantRow = rows.find((row) =>
            row.textContent?.includes("Participant 2"),
        ) as HTMLElement;
        const accountRow = rows.find((row) =>
            row.textContent?.includes("You (by Marina Souza)"),
        ) as HTMLElement;
        const participantAvatar = participantRow.querySelector(".sofa-avatar") as HTMLElement;
        const accountAvatar = accountRow.querySelector(".sofa-avatar") as HTMLElement;
        expect(participantAvatar.classList.contains("poph-avatar--plain")).toBe(true);
        expect(participantAvatar.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(accountAvatar.classList.contains("poph-avatar--plain")).toBe(false);
        expect(accountAvatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
    });

    it("shows reactions to a read-level user without a working trigger or remove", async () => {
        build(
            {
                can_react: false,
                reactions: [{ emoji: "👍", count: 1, reactors: [account] }],
            },
            controls(),
        );

        const trigger = screen.getByRole("button", { name: "React to Ana Paula's message" });
        expect(trigger).toHaveAttribute("aria-disabled", "true");
        expect(trigger).toHaveAttribute("tabindex", "-1");

        await userEvent.setup().click(screen.getByRole("button", { name: /1 reactions: 👍 1/ }));
        expect(await screen.findByText(/You can see reactions, but you cannot react/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Remove your reaction" })).toBeNull();
    });

    it("shows the rollback error with a retry action", async () => {
        const reactionControls = controls({
            error: { key: "conversation.reactions.errorChannel", choice: "👍" },
        });
        build({}, reactionControls);

        expect(screen.getByRole("alert")).toHaveTextContent(/Could not react/);
        expect(screen.getByRole("alert")).toHaveTextContent(/previous reaction was kept/);
        await userEvent.setup().click(screen.getByRole("button", { name: "Try again" }));
        expect(reactionControls.onRetry).toHaveBeenCalledWith("msg_1");
    });

    it("opens the quick bar on a 450 ms touch long press", () => {
        vi.useFakeTimers();
        const { container } = build();
        const card = container.querySelector(".poph-conv-msg__card");
        expect(card).not.toBeNull();

        const down = new Event("pointerdown", { bubbles: true });
        Object.assign(down, { pointerType: "touch", clientX: 10, clientY: 10 });
        fireEvent(card!, down);
        act(() => {
            vi.advanceTimersByTime(LONG_PRESS_MS - 1);
        });
        expect(screen.queryByRole("toolbar")).toBeNull();
        act(() => {
            vi.advanceTimersByTime(1);
        });
        expect(screen.getByRole("toolbar", { name: "Quick reactions" })).toBeInTheDocument();
    });

    it("cancels the long press when the touch moves to scroll", () => {
        vi.useFakeTimers();
        const { container } = build();
        const card = container.querySelector(".poph-conv-msg__card");

        const down = new Event("pointerdown", { bubbles: true });
        Object.assign(down, { pointerType: "touch", clientX: 10, clientY: 10 });
        fireEvent(card!, down);
        const move = new Event("pointermove", { bubbles: true });
        Object.assign(move, { pointerType: "touch", clientX: 10, clientY: 60 });
        fireEvent(card!, move);
        act(() => {
            vi.advanceTimersByTime(LONG_PRESS_MS + 50);
        });
        expect(screen.queryByRole("toolbar")).toBeNull();
    });

    it("clamps the quick bar inside a 390px viewport for a right-side message near the top", async () => {
        const rectSpy = vi
            .spyOn(HTMLElement.prototype, "getBoundingClientRect")
            .mockReturnValue({
                left: 340,
                top: 24,
                right: 382,
                bottom: 56,
                width: 42,
                height: 32,
                x: 340,
                y: 24,
                toJSON: () => ({}),
            } as DOMRect);
        const widthSpy = vi
            .spyOn(window, "innerWidth", "get")
            .mockReturnValue(390);
        const heightSpy = vi
            .spyOn(window, "innerHeight", "get")
            .mockReturnValue(844);
        try {
            build({ direction: "out", origin: "agent", role: "assistant", author_name: "Bia" });
            await userEvent.setup().click(
                screen.getByRole("button", { name: "React to Bia's message" }),
            );
            const bar = screen.getByRole("toolbar", { name: "Quick reactions" }) as HTMLElement;
            expect(bar.classList.contains("poph-quick-reactions--portal")).toBe(true);
            const left = Number.parseFloat(bar.style.left);
            const top = Number.parseFloat(bar.style.top);
            expect(left).toBeGreaterThanOrEqual(8);
            expect(left).toBeLessThanOrEqual(390 - 8);
            expect(top).toBeGreaterThanOrEqual(8);
        } finally {
            rectSpy.mockRestore();
            widthSpy.mockRestore();
            heightSpy.mockRestore();
        }
    });
});
