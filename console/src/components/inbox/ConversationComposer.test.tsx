import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConversationComposer } from "./ConversationComposer";

function build(overrides: Partial<Parameters<typeof ConversationComposer>[0]> = {}) {
    const onSend = vi.fn(async () => true);
    const onReload = vi.fn();
    const view = render(
        <ConversationComposer
            canReply={true}
            closed={false}
            aiActive={true}
            actorName="Marina Souza"
            sending={false}
            error={null}
            conflict={false}
            onReload={onReload}
            onSend={onSend}
            {...overrides}
        />,
    );
    return { view, onSend, onReload };
}

describe("conversation composer", () => {
    it("sends the typed text on Enter and clears the field", async () => {
        const user = userEvent.setup();
        const { onSend } = build();

        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "Good morning!{Enter}");

        await waitFor(() => expect(onSend).toHaveBeenCalledWith("Good morning!"));
        await waitFor(() => expect(field).toHaveValue(""));
    });

    it("keeps Send and take over as the primary action while the AI drives", async () => {
        const user = userEvent.setup();
        const onSend = vi.fn(async () => false);
        build({ onSend });

        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "I can take over");

        const button = screen.getByRole("button", { name: "Send and take over" });
        expect(button).toBeEnabled();
        await user.click(button);

        await waitFor(() => expect(onSend).toHaveBeenCalledWith("I can take over"));
        expect(field).toHaveValue("I can take over");
        expect(screen.getByText("Send and take over pauses the AI assistant.")).toBeInTheDocument();
    });

    it("does not send an empty text", async () => {
        const user = userEvent.setup();
        const { onSend } = build();

        await user.click(screen.getByRole("button", { name: "Send and take over" }));
        expect(onSend).not.toHaveBeenCalled();
    });

    it("reads only for a viewer", () => {
        build({ canReply: false, aiActive: false });

        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
        expect(
            screen.getByText("You can read and mark as read, but you cannot reply."),
        ).toBeInTheDocument();
    });

    it("keeps a closed conversation read-only without a send button", () => {
        build({ closed: true });

        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeDisabled();
        expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeInTheDocument();
    });

    it("keeps the draft and offers a reload on a version conflict", async () => {
        const { onReload } = build({ aiActive: false, conflict: true, onSend: vi.fn(async () => false) });

        expect(screen.getByText("This conversation changed. Reload to continue.")).toBeInTheDocument();
        expect(screen.getByText("Draft kept")).toBeInTheDocument();

        await userEvent.setup().click(screen.getByRole("button", { name: "Reload" }));
        expect(onReload).toHaveBeenCalledTimes(1);
    });

    it("queues an attachment and blocks the text alone", async () => {
        const { view } = build();
        const input = view.container.querySelector('input[type="file"]');
        expect(input).not.toBeNull();

        fireEvent.change(input as HTMLInputElement, {
            target: { files: [new File(["x"], "exam.pdf", { type: "application/pdf" })] },
        });

        expect(screen.getByText("exam.pdf")).toBeInTheDocument();
        expect(
            screen.getByText(/Attachments cannot be sent yet in this version/),
        ).toBeInTheDocument();

        const remove = screen.getByRole("button", { name: "Remove exam.pdf" });
        fireEvent.click(remove);
        expect(screen.queryByText("exam.pdf")).toBeNull();
    });

    it("shows the send failure", () => {
        build({ error: "The message was not sent. Try again." });

        expect(screen.getByRole("alert")).toHaveTextContent("The message was not sent.");
    });
});
