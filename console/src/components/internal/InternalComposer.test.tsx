import { describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { InternalComposer } from "./InternalComposer";

function setup(overrides: Partial<Parameters<typeof InternalComposer>[0]> = {}) {
    const onChange = vi.fn();
    const onSend = vi.fn();
    render(
        <InternalComposer
            value=""
            sending={false}
            readOnly={false}
            placeholder="Internal message to Reception shift…"
            error={null}
            onChange={onChange}
            onSend={onSend}
            {...overrides}
        />,
    );
    return { onChange, onSend };
}

describe("InternalComposer", () => {
    it("keeps the attachment control disabled and explains why", () => {
        setup();
        const attach = screen.getByRole("button", { name: "Attach file" });
        expect(attach).toBeDisabled();
        expect(
            screen.getByText(
                "Attachment in an internal conversation arrives when the backend accepts files.",
            ),
        ).toBeInTheDocument();
    });

    it("sends with Enter and keeps Shift+Enter for a new line", async () => {
        const user = userEvent.setup();
        const { onSend } = setup({ value: "A message" });
        const field = screen.getByRole("textbox", { name: "Internal message" });

        await user.click(field);
        await user.keyboard("{Shift>}{Enter}{/Shift}");
        expect(onSend).not.toHaveBeenCalled();

        await user.keyboard("{Enter}");
        expect(onSend).toHaveBeenCalledTimes(1);
    });

    it("blocks the send while the draft is empty or the request runs", () => {
        const empty = setup();
        expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
        empty.onSend.mockClear();

        cleanup();
        setup({ value: "A message", sending: true });
        const send = screen.getByRole("button", { name: "Send" });
        expect(send).toBeDisabled();
    });

    it("turns the composer read only for a profile without writing", () => {
        setup({ readOnly: true });
        expect(screen.getByRole("textbox", { name: "Internal message" })).toBeDisabled();
        expect(
            screen.getByText(
                "Your profile reads the internal conversations, without sending messages.",
            ),
        ).toBeInTheDocument();
    });

    it("shows the send failure next to the composer", () => {
        setup({ value: "A message", error: "Could not send the message." });
        expect(screen.getByRole("alert")).toHaveTextContent("Could not send the message.");
    });
});
