import { describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { AttachmentUploadRequest } from "../inbox/AttachmentQueue";
import { InternalComposer } from "./InternalComposer";

function setup(overrides: Partial<Parameters<typeof InternalComposer>[0]> = {}) {
    const onChange = vi.fn();
    const onSend = vi.fn();
    const view = render(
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
    return { view, onChange, onSend };
}

describe("InternalComposer", () => {
    it("keeps the attachment control disabled without a conversation", () => {
        setup();
        const attach = screen.getByRole("button", {
            name: "Attachments cannot be sent yet",
        });
        expect(attach).toBeDisabled();
    });

    it("enables attach and sends a file with the caption as a participant", async () => {
        const user = userEvent.setup({ applyAccept: false });
        const calls: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            calls.push(request);
            return undefined;
        });
        const { view, onChange } = setup({
            value: "Team caption",
            orgId: "org_1",
            conversationId: "conv_d",
            onUploadFile: upload,
        });
        const attach = screen.getByRole("button", { name: "Attach file" });
        expect(attach).toBeEnabled();
        const input = view.container.querySelector('input[type="file"]') as HTMLInputElement;
        expect(input.accept).toContain("application/pdf");
        const file = new File(["content"], "sheet.pdf", { type: "application/pdf" });
        await user.upload(input, file);
        expect(screen.getByText("sheet.pdf")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(calls[0]?.file.name).toBe("sheet.pdf");
        expect(calls[0]?.caption).toBe("Team caption");
        expect(calls[0]?.clientMessageId).not.toBe("");
        await waitFor(() => expect(onChange).toHaveBeenCalledWith(""));
    });

    it("disables attach for a read-only viewer with the internal reason", () => {
        setup({
            readOnly: true,
            orgId: "org_1",
            conversationId: "conv_d",
        });
        const attach = screen.getByRole("button", {
            name: "Your profile reads the internal conversations, without sending messages.",
        });
        expect(attach).toBeDisabled();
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

    it("enrolls audio dropped on the composer and sends it", async () => {
        const calls: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            calls.push(request);
            return undefined;
        });
        setup({ orgId: "org_1", conversationId: "conv_d", onUploadFile: upload });
        const field = screen.getByRole("textbox", { name: "Internal message" });
        const form = field.closest("form");
        if (form === null) throw new Error("internal composer form not rendered");
        fireEvent.drop(form, {
            dataTransfer: {
                files: [new File(["content"], "voice.m4a", { type: "audio/m4a" })],
                types: ["Files"],
            },
        });

        expect(screen.getByText("voice.m4a")).toBeInTheDocument();
        await userEvent.setup().click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(calls[0]?.file.name).toBe("voice.m4a");
    });

    it("enrolls audio pasted into the composer", async () => {
        const calls: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            calls.push(request);
            return undefined;
        });
        setup({ orgId: "org_1", conversationId: "conv_d", onUploadFile: upload });
        const field = screen.getByRole("textbox", { name: "Internal message" });
        fireEvent.paste(field, {
            clipboardData: {
                files: [new File(["content"], "pasted.mp3", { type: "audio/mpeg" })],
                types: ["Files"],
                items: [],
            },
        });

        expect(screen.getByText("pasted.mp3")).toBeInTheDocument();
        await userEvent.setup().click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(calls[0]?.file.name).toBe("pasted.mp3");
    });

    it("rejects a refused type dropped on the composer", () => {
        const upload = vi.fn(async () => undefined);
        setup({ orgId: "org_1", conversationId: "conv_d", onUploadFile: upload });
        const field = screen.getByRole("textbox", { name: "Internal message" });
        const form = field.closest("form");
        if (form === null) throw new Error("internal composer form not rendered");
        fireEvent.drop(form, {
            dataTransfer: {
                files: [new File(["content"], "setup.exe", { type: "application/x-msdownload" })],
                types: ["Files"],
            },
        });

        expect(upload).not.toHaveBeenCalled();
        expect(screen.getByText("File type not accepted.")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    });

    it("shows the send failure next to the composer", () => {
        setup({ value: "A message", error: "Could not send the message." });
        expect(screen.getByRole("alert")).toHaveTextContent("Could not send the message.");
    });
});
