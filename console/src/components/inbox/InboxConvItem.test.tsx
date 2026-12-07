import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import type { InboxConversation } from "../../api/inbox";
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

type ItemOptions = {
    selected?: boolean;
    typing?: boolean;
    onAssume?: (conversation: InboxConversation) => void;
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
                    onAssume={options.onAssume}
                />
            </ul>
        </MemoryRouter>,
    );
}

describe("InboxConvItem", () => {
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
});
