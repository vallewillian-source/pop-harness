import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConversationFileError } from "../../api/conversationFiles";
import type { ReplyTarget } from "../../replies/types";
import type { AttachmentUploadRequest } from "./AttachmentQueue";
import { ConversationComposer } from "./ConversationComposer";
import { resetDrafts, storeDraft, storeDraftReply } from "./useDrafts";

const TARGET: ReplyTarget = {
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
};

function makeFile(name: string, type: string, size = 32): File {
    const file = new File([new Uint8Array([1, 2, 3])], name, { type });
    Object.defineProperty(file, "size", { value: size });
    return file;
}

function props(overrides: Partial<Parameters<typeof ConversationComposer>[0]> = {}) {
    return {
        canReply: true,
        closed: false,
        aiActive: false,
        actorName: "Marina Souza",
        sending: false,
        error: null,
        conflict: false,
        onReload: vi.fn(),
        onSend: vi.fn(async () => true),
        draftKey: "conv_reply",
        ...overrides,
    };
}

function build(
    overrides: Partial<Parameters<typeof ConversationComposer>[0]> = {},
) {
    const all = props(overrides);
    const view = render(<ConversationComposer {...all} />);
    return { view, ...all };
}

beforeEach(() => {
    resetDrafts();
});

describe("conversation composer reply banner", () => {
    it("opens focused with the announcement and hint, and cancels keeping the text", async () => {
        const user = userEvent.setup();
        storeDraft("conv_reply", "Hello there");
        storeDraftReply("conv_reply", TARGET);
        build();

        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Esc cancels the reply")).toBeInTheDocument();
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        await waitFor(() => expect(field).toHaveFocus());

        await user.click(screen.getByRole("button", { name: "Cancel reply" }));
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();
        expect(field).toHaveValue("Hello there");
        await waitFor(() => expect(field).toHaveFocus());
    });

    it("cancels on Escape only when no menu, dialog or list is open", () => {
        storeDraft("conv_reply", "Keep me");
        storeDraftReply("conv_reply", TARGET);
        build();
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });

        for (const role of ["menu", "dialog", "listbox"]) {
            const overlay = document.createElement("div");
            overlay.setAttribute("role", role);
            document.body.append(overlay);
            fireEvent.keyDown(overlay, { key: "Escape" });
            expect(
                screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
            ).toBeInTheDocument();
            overlay.remove();
        }

        fireEvent.keyDown(field, { key: "Escape" });
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();
        expect(field).toHaveValue("Keep me");
    });

    it("keeps text and citation per conversation when switching draft keys", () => {
        storeDraft("conv_a", "Draft A");
        storeDraftReply("conv_a", TARGET);
        storeDraft("conv_b", "Draft B");
        const all = props({ draftKey: "conv_a" });
        const view = render(<ConversationComposer {...all} />);

        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Draft A");

        view.rerender(<ConversationComposer {...all} draftKey="conv_b" />);
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Draft B");

        view.rerender(<ConversationComposer {...all} draftKey="conv_a" />);
        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Draft A");
    });

    it("sends the reply id, clears only after acceptance and keeps both on failure", async () => {
        const user = userEvent.setup();
        storeDraft("conv_reply", "Hello");
        storeDraftReply("conv_reply", TARGET);
        const onSend = vi.fn(async () => true);
        build({ onSend });

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() =>
            expect(onSend).toHaveBeenCalledWith("Hello", TARGET.message_id),
        );
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        await waitFor(() => expect(field).toHaveValue(""));
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();

        storeDraft("conv_reply", "Plain");
        await waitFor(() => expect(field).toHaveValue("Plain"));
        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(onSend).toHaveBeenCalledTimes(2));
        expect(onSend.mock.calls[1]).toEqual(["Plain"]);
    });

    it("keeps text and citation when the send fails", async () => {
        const user = userEvent.setup();
        storeDraft("conv_reply", "Hello");
        storeDraftReply("conv_reply", TARGET);
        const onSend = vi.fn(async () => false);
        build({ onSend });

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(onSend).toHaveBeenCalledTimes(1));
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Hello");
        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeInTheDocument();
    });

    it("drops the banner, keeps the text and warns when the target is gone", async () => {
        const user = userEvent.setup();
        storeDraft("conv_reply", "Still here");
        storeDraftReply("conv_reply", TARGET);
        const onSend = vi.fn(async () => "reply_target_not_found" as const);
        build({ onSend });

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(onSend).toHaveBeenCalledTimes(1));
        await waitFor(() =>
            expect(
                screen.getByText("The message you were replying to no longer exists."),
            ).toBeInTheDocument(),
        );
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        });
        expect(field).toHaveValue("Still here");

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(onSend).toHaveBeenCalledTimes(2));
        expect(onSend.mock.calls[1]).toEqual(["Still here"]);
    });
});

describe("conversation composer reply with files", () => {
    it("puts the citation on the first file only and keeps it on retry", async () => {
        const user = userEvent.setup({ applyAccept: false });
        storeDraft("conv_reply", "Caption for the pair");
        storeDraftReply("conv_reply", TARGET);
        const uploads: AttachmentUploadRequest[] = [];
        let failFirst = true;
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            uploads.push(request);
            if (request.file.name === "first.pdf" && failFirst) {
                failFirst = false;
                throw new ConversationFileError(503, "storage_unavailable", "down");
            }
            return undefined;
        });
        const { view } = build({
            channel: "whatsapp",
            onUploadFile: upload,
        });
        const input = view.container.querySelector(
            'input[type="file"]',
        ) as HTMLInputElement;
        if (input === null) throw new Error("file input not rendered");
        await user.upload(input, [
            makeFile("first.pdf", "application/pdf"),
            makeFile("second.pdf", "application/pdf"),
        ]);

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(uploads).toHaveLength(1));
        expect(uploads[0]?.file.name).toBe("first.pdf");
        expect(uploads[0]?.replyToMessageId).toBe(TARGET.message_id);
        expect(
            screen.getByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Caption for the pair");

        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(uploads).toHaveLength(3));
        expect(uploads[1]?.file.name).toBe("first.pdf");
        expect(uploads[1]?.replyToMessageId).toBe(TARGET.message_id);
        expect(uploads[2]?.file.name).toBe("second.pdf");
        expect(uploads[2]?.replyToMessageId).toBeUndefined();
        await waitFor(() =>
            expect(
                screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
            ).toBeNull(),
        );
        await waitFor(() =>
            expect(
                screen.getByRole("textbox", { name: "Message to the customer" }),
            ).toHaveValue(""),
        );
    });

    it("drops the banner and keeps the caption and file when the target is gone", async () => {
        const user = userEvent.setup({ applyAccept: false });
        storeDraft("conv_reply", "Keep this caption");
        storeDraftReply("conv_reply", TARGET);
        const uploads: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            uploads.push(request);
            throw new ConversationFileError(
                404,
                "reply_target_not_found",
                "the message to reply to was not found",
            );
        });
        const { view } = build({
            channel: "whatsapp",
            onUploadFile: upload,
        });
        const input = view.container.querySelector(
            'input[type="file"]',
        ) as HTMLInputElement;
        if (input === null) throw new Error("file input not rendered");
        await user.upload(input, [makeFile("gone.pdf", "application/pdf")]);

        await user.click(screen.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(uploads).toHaveLength(1));
        expect(uploads[0]?.replyToMessageId).toBe(TARGET.message_id);
        expect(
            screen.queryByRole("group", { name: "Replying to Ana Paula Ribeiro" }),
        ).toBeNull();
        expect(
            screen.getByRole("textbox", { name: "Message to the customer" }),
        ).toHaveValue("Keep this caption");
        expect(
            screen.getAllByText("The message you were replying to no longer exists."),
        ).toHaveLength(1);
        expect(screen.getByText("gone.pdf")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(uploads).toHaveLength(2));
        expect(uploads[1]?.replyToMessageId).toBeUndefined();
    });
});
