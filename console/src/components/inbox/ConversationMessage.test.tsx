import { describe, expect, it } from "vitest";
import { render, screen, within } from "@testing-library/react";
import type { ConversationMessage as Message } from "../../api/conversation";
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

function build(overrides: Partial<Message> = {}) {
    return render(
        <ul>
            <ConversationMessage
                message={message(overrides)}
                orgId="org_1"
                conversationId="conv_1"
                clientName="Ana Paula"
                agentName="Bia"
                actorName="Marina Souza"
            />
        </ul>,
    );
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

    it("links an attachment with the url the API returned", () => {
        build({
            attachments: [
                { id: "att_1", name: "exam.pdf", url: "https://files.example/exam.pdf" },
            ],
        });

        const link = screen.getByRole("link", { name: "exam.pdf" });
        expect(link).toHaveAttribute("href", "https://files.example/exam.pdf");
    });

    it("builds the download path from the attachment id", () => {
        build({ attachments: ["5b0f3c9e-9a71-4a4e-8f1a-0b0a8e6f2e11"] });

        const link = screen.getByRole("link", { name: "Attachment" });
        expect(link).toHaveAttribute(
            "href",
            "/admin/v1/orgs/org_1/conversations/conv_1/attachments/5b0f3c9e-9a71-4a4e-8f1a-0b0a8e6f2e11",
        );
    });

    it("shows a placeholder when the attachment has no url", () => {
        build({ attachments: [{ name: "no-url.png" }] });

        const item = screen.getByText(/no-url\.png/);
        expect(within(item).getByText(/Attachment unavailable/)).toBeInTheDocument();
        expect(screen.queryByRole("link")).toBeNull();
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
