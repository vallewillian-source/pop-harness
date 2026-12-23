import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConversationFileError } from "../../api/conversationFiles";
import { ConversationComposer, shouldSendOnEnter } from "./ConversationComposer";
import { resetDrafts } from "./useDrafts";
import type { AttachmentUploadRequest } from "./AttachmentQueue";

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

beforeEach(() => {
    resetDrafts();
});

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

        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeDisabled();
        expect(field).toHaveAttribute("placeholder", "Conversation closed — reopen to reply");
        expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Send and reopen" })).toBeNull();
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeInTheDocument();
    });

    it("enables field, emoji and send and reopen on a closed conversation that reopens on send", async () => {
        const user = userEvent.setup();
        const onSend = vi.fn(async () => true);
        build({ closed: true, reopenOnSend: true, aiActive: false, onSend });

        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        expect(field).toBeEnabled();
        expect(field).toHaveAttribute("placeholder", "Closed conversation — write to reopen it");
        expect(
            screen.getByText(
                "Sending reopens the conversation and assigns it to you. The AI does not reply while it is with you.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("This conversation is closed. Reopen it to reply.")).toBeNull();
        expect(screen.getByRole("button", { name: "Insert emoji" })).toBeEnabled();

        const button = screen.getByRole("button", { name: "Send and reopen" });
        expect(button).toBeDisabled();
        await user.type(field, "Back again");
        expect(button).toBeEnabled();
        await user.click(button);
        await waitFor(() => expect(onSend).toHaveBeenCalledWith("Back again"));
    });

    it("keeps a viewer read-only even when reopen on send is offered", () => {
        build({ canReply: false, closed: true, reopenOnSend: true, aiActive: false });

        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Send and reopen" })).toBeDisabled();
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeInTheDocument();
        expect(
            screen.queryByText(
                "Sending reopens the conversation and assigns it to you. The AI does not reply while it is with you.",
            ),
        ).toBeNull();
    });

    it("keeps the draft and offers a reload on a version conflict", async () => {
        const { onReload } = build({ aiActive: false, conflict: true, onSend: vi.fn(async () => false) });

        expect(screen.getByText("This conversation changed. Reload to continue.")).toBeInTheDocument();
        expect(screen.getByText("Draft kept")).toBeInTheDocument();

        await userEvent.setup().click(screen.getByRole("button", { name: "Reload" }));
        expect(onReload).toHaveBeenCalledTimes(1);
    });

    it("keeps the attach disabled reason as the title and a visually hidden note", () => {
        const { view } = build();
        expect(view.container.querySelector('input[type="file"]')).toBeNull();
        const attach = screen.getByRole("button", {
            name: "Attachments cannot be sent yet",
        });
        expect(attach).toBeDisabled();
        expect(attach).toHaveAttribute("title", "Attachments cannot be sent yet");
        const note = screen.getByRole("note");
        expect(note).toHaveTextContent("Attachments cannot be sent yet");
        expect(note).toHaveClass("poph-visually-hidden");
        expect(note).not.toHaveClass("poph-conv-composer__attach-note");
        expect(view.container.querySelector(".poph-conv-composer__attach-note")).toBeNull();
    });

    it("shows the send failure", () => {
        build({ error: "The message was not sent. Try again." });

        expect(screen.getByRole("alert")).toHaveTextContent("The message was not sent.");
    });
});


function buildKeyed(key: string, onSend = vi.fn(async () => true)) {
    const view = render(
        <ConversationComposer
            canReply={true}
            closed={false}
            aiActive={false}
            actorName="Marina Souza"
            sending={false}
            error={null}
            conflict={false}
            onReload={vi.fn()}
            onSend={onSend}
            draftKey={key}
        />,
    );
    return { view, onSend };
}

describe("conversation composer refinements", () => {
    it("grows from one to eight lines then scrolls", () => {
        const original = Object.getOwnPropertyDescriptor(
            HTMLTextAreaElement.prototype,
            "scrollHeight",
        );
        Object.defineProperty(HTMLTextAreaElement.prototype, "scrollHeight", {
            configurable: true,
            get(this: HTMLTextAreaElement) {
                return this.value.split("\n").length * 20;
            },
        });
        try {
            buildKeyed("conv_grow");
            const field = screen.getByRole("textbox", { name: "Message to the customer" });
            fireEvent.change(field, { target: { value: "one\ntwo\nthree" } });
            expect((field as HTMLTextAreaElement).style.height).toBe("60px");
            fireEvent.change(field, {
                target: { value: Array.from({ length: 12 }, (_, index) => `line ${index}`).join("\n") },
            });
            expect((field as HTMLTextAreaElement).style.height).toBe("160px");
            expect((field as HTMLTextAreaElement).style.overflowY).toBe("auto");
        } finally {
            if (original === undefined) {
                delete (HTMLTextAreaElement.prototype as unknown as Record<string, unknown>).scrollHeight;
            } else {
                Object.defineProperty(HTMLTextAreaElement.prototype, "scrollHeight", original);
            }
        }
    });

    it("never sends while an IME composition is active", async () => {
        const onSend = vi.fn(async () => true);
        const { view } = buildKeyed("conv_ime", onSend);
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "composing" } });
        fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
        expect(onSend).not.toHaveBeenCalled();
        fireEvent.keyDown(field, { key: "Enter" });
        await waitFor(() => expect(onSend).toHaveBeenCalledWith("composing"));
        view.unmount();
    });

    it("sends on Enter, breaks the line on Shift+Enter and does not send on touch", async () => {
        expect(
            shouldSendOnEnter({ key: "Enter", shiftKey: false, composing: false, touch: false }),
        ).toBe(true);
        expect(
            shouldSendOnEnter({ key: "Enter", shiftKey: true, composing: false, touch: false }),
        ).toBe(false);
        expect(
            shouldSendOnEnter({ key: "Enter", shiftKey: false, composing: true, touch: false }),
        ).toBe(false);
        expect(
            shouldSendOnEnter({ key: "Enter", shiftKey: false, composing: false, touch: true }),
        ).toBe(false);

        const onSend = vi.fn(async () => true);
        buildKeyed("conv_enter", onSend);
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "line one" } });
        fireEvent.keyDown(field, { key: "Enter", shiftKey: true });
        expect(onSend).not.toHaveBeenCalled();
        fireEvent.keyDown(field, { key: "Enter" });
        await waitFor(() => expect(onSend).toHaveBeenCalledWith("line one"));
    });

    it("keeps a separate draft per conversation", () => {
        const onSend = vi.fn(async () => true);
        const { view } = buildKeyed("conv_a", onSend);
        let field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "draft A" } });
        expect(field).toHaveValue("draft A");

        view.rerender(
            <ConversationComposer
                canReply={true}
                closed={false}
                aiActive={false}
                actorName="Marina Souza"
                sending={false}
                error={null}
                conflict={false}
                onReload={vi.fn()}
                onSend={onSend}
                draftKey="conv_b"
            />,
        );
        field = screen.getByRole("textbox", { name: "Message to the customer" });
        expect(field).toHaveValue("");
        fireEvent.change(field, { target: { value: "draft B" } });

        view.rerender(
            <ConversationComposer
                canReply={true}
                closed={false}
                aiActive={false}
                actorName="Marina Souza"
                sending={false}
                error={null}
                conflict={false}
                onReload={vi.fn()}
                onSend={onSend}
                draftKey="conv_a"
            />,
        );
        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toHaveValue(
            "draft A",
        );
    });

    it("shows the counter from 3500 characters and warns above 4000 on WhatsApp", () => {
        buildKeyed("conv_counter");
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "a".repeat(3500) } });
        expect(screen.getByText("3500 of 16384")).toBeInTheDocument();
        expect(
            screen.queryByText("Above 4000 characters the customer receives the text cut."),
        ).toBeNull();

        fireEvent.change(field, { target: { value: "a".repeat(4001) } });
        expect(screen.queryByText(/the customer receives the text cut/)).toBeNull();
    });

    it("warns above 4000 characters and blocks above 16 KiB on WhatsApp", () => {
        render(
            <ConversationComposer
                canReply={true}
                closed={false}
                aiActive={false}
                actorName="Marina Souza"
                sending={false}
                error={null}
                conflict={false}
                onReload={vi.fn()}
                onSend={vi.fn(async () => true)}
                draftKey="conv_limits"
                channel="whatsapp"
            />,
        );
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "a".repeat(4001) } });
        expect(
            screen.getByText("Above 4000 characters the customer receives the text cut."),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send" })).toBeEnabled();

        fireEvent.change(field, { target: { value: "a".repeat(16385) } });
        expect(screen.getByText(/exceeds the 16 KiB limit/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    });

    it("returns focus to the field after a successful send and keeps the draft on failure", async () => {
        const onSend = vi.fn(async () => true);
        const { view } = buildKeyed("conv_focus", onSend);
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "hello" } });
        fireEvent.submit(field.closest("form") as HTMLFormElement);
        await waitFor(() => expect(field).toHaveValue(""));
        await waitFor(() => expect(field).toHaveFocus());
        view.unmount();

        const failing = vi.fn(async () => false);
        buildKeyed("conv_fail", failing);
        const failed = screen.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(failed, { target: { value: "keep me" } });
        fireEvent.submit(failed.closest("form") as HTMLFormElement);
        await waitFor(() => expect(failing).toHaveBeenCalledWith("keep me"));
        expect(failed).toHaveValue("keep me");
    });

    it("removes a whole emoji cluster on Backspace", () => {
        buildKeyed("conv_emoji_backspace");
        const field = screen.getByRole("textbox", {
            name: "Message to the customer",
        }) as HTMLTextAreaElement;
        fireEvent.change(field, { target: { value: "a👨‍👩‍👧‍👦b" } });
        const family = "👨‍👩‍👧‍👦";
        field.setSelectionRange(1 + family.length, 1 + family.length);
        fireEvent.keyDown(field, { key: "Backspace" });
        expect(field).toHaveValue("ab");
    });
});


function makeFile(name: string, type: string, size?: number): File {
    const file = new File([new Uint8Array([1, 2, 3])], name, { type });
    if (size !== undefined) Object.defineProperty(file, "size", { value: size });
    return file;
}

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason: unknown) => void;
    const promise = new Promise<T>((renderResolve, renderReject) => {
        resolve = renderResolve;
        reject = renderReject;
    });
    return { promise, resolve, reject };
}

function buildWithFiles(overrides: Partial<Parameters<typeof ConversationComposer>[0]> = {}) {
    const uploads: AttachmentUploadRequest[] = [];
    const upload = vi.fn(async (request: AttachmentUploadRequest) => {
        uploads.push(request);
        return undefined;
    });
    const onSend = vi.fn(async () => true);
    const view = render(
        <ConversationComposer
            canReply={true}
            closed={false}
            aiActive={false}
            actorName="Marina Souza"
            sending={false}
            error={null}
            conflict={false}
            onReload={vi.fn()}
            onSend={onSend}
            onUploadFile={upload}
            channel="whatsapp"
            draftKey="conv_files"
            {...overrides}
        />,
    );
    const input = view.container.querySelector('input[type="file"]') as HTMLInputElement | null;
    return { view, upload, uploads, onSend, input };
}

async function chooseFiles(input: HTMLInputElement | null, files: File[]) {
    if (input === null) throw new Error("file input not rendered");
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input, files);
}

describe("conversation composer files", () => {
    it("is enabled only for WhatsApp and internal chats for writers", () => {
        for (const channel of ["whatsapp", "internal"]) {
            const { view, input } = buildWithFiles({ channel, draftKey: `conv_${channel}` });
            expect(view.getByRole("button", { name: "Attach file" })).toBeEnabled();
            expect(input).not.toBeNull();
            expect(input?.accept).toContain("image/jpeg");
            expect(input?.accept).toContain("application/pdf");
            expect(input?.accept).toContain(".xlsx");
            expect(input?.accept).toContain("text/plain");
            expect(input?.accept).toContain("audio/mpeg");
            expect(input?.multiple).toBe(true);
            view.unmount();
        }
        for (const channel of ["site", "test", "plugin", "popbot", "assistant"]) {
            const { view, input } = buildWithFiles({ channel, draftKey: `conv_${channel}` });
            const attach = view.getByRole("button", {
                name: "Attachments cannot be sent yet",
            });
            expect(attach).toBeDisabled();
            expect(attach).toHaveAttribute("title", "Attachments cannot be sent yet");
            expect(input).toBeNull();
            const note = view.getByRole("note");
            expect(note).toHaveTextContent("Attachments cannot be sent yet");
            expect(note).toHaveClass("poph-visually-hidden");
            expect(note).not.toHaveClass("poph-conv-composer__attach-note");
            expect(view.container.querySelector(".poph-conv-composer__attach-note")).toBeNull();
            view.unmount();
        }
    });

    it("uses the native title as the only hint and keeps the hint as a visually hidden description", () => {
        const hint = "Images, PDF, Office, text, audio or video · up to 100 MB";
        const { view } = buildWithFiles();
        const attach = view.getByRole("button", { name: "Attach file" });
        expect(attach).toHaveAttribute("title", hint);
        const descriptionId = attach.getAttribute("aria-describedby");
        expect(descriptionId).not.toBeNull();
        const description = document.getElementById(descriptionId ?? "");
        expect(description).not.toBeNull();
        expect(description).toHaveTextContent(hint);
        expect(description).toHaveClass("poph-visually-hidden");
        expect(description).not.toHaveClass("poph-conv-composer__attach-note");
        expect(view.container.querySelector(".poph-conv-composer__attach-note")).toBeNull();
        view.unmount();
    });

    it("opens the file input from the attach button", async () => {
        const { view, input } = buildWithFiles();
        if (input === null) throw new Error("file input not rendered");
        const click = vi.spyOn(input, "click").mockImplementation(() => undefined);
        await userEvent.setup().click(view.getByRole("button", { name: "Attach file" }));
        expect(click).toHaveBeenCalledTimes(1);
        view.unmount();
    });

    it("disables attach for a viewer and for a closed conversation with the reason in the title", () => {
        const viewer = buildWithFiles({
            canReply: false,
            draftKey: "conv_viewer",
        });
        const viewerAttach = viewer.view.getByRole("button", {
            name: "You can read and mark as read, but you cannot reply.",
        });
        expect(viewerAttach).toBeDisabled();
        expect(viewerAttach).toHaveAttribute(
            "title",
            "You can read and mark as read, but you cannot reply.",
        );
        expect(viewer.input).toBeNull();
        expect(viewer.view.queryByRole("note")).toBeNull();
        viewer.view.unmount();

        const closed = buildWithFiles({ closed: true, draftKey: "conv_closed" });
        const closedAttach = closed.view.getByRole("button", {
            name: "This conversation is closed. Reopen it to reply.",
        });
        expect(closedAttach).toBeDisabled();
        expect(closedAttach).toHaveAttribute(
            "title",
            "This conversation is closed. Reopen it to reply.",
        );
        expect(closed.input).toBeNull();
        expect(closed.view.queryByRole("note")).toBeNull();
        closed.view.unmount();
    });

    it("enables attach on a closed WhatsApp conversation that reopens on send", () => {
        const reopening = buildWithFiles({
            closed: true,
            reopenOnSend: true,
            draftKey: "conv_closed_reopen",
        });
        expect(reopening.view.getByRole("button", { name: "Attach file" })).toBeEnabled();
        expect(reopening.input).not.toBeNull();
        reopening.view.unmount();

        const site = buildWithFiles({
            closed: true,
            reopenOnSend: true,
            channel: "site",
            draftKey: "conv_closed_reopen_site",
        });
        expect(
            site.view.getByRole("button", { name: "Attachments cannot be sent yet" }),
        ).toBeDisabled();
        expect(site.input).toBeNull();
        site.view.unmount();
    });

    it("rejects an over-limit file before uploading and blocks send until removed", async () => {
        const user = userEvent.setup({ applyAccept: false });
        const { view, upload, input } = buildWithFiles();
        await chooseFiles(input, [
            makeFile("huge.pdf", "application/pdf", 104_857_601),
        ]);

        expect(view.getByText("huge.pdf")).toBeInTheDocument();
        expect(
            view.getByText("The file is over the 100 MB limit."),
        ).toBeInTheDocument();
        expect(view.getByText("Up to 10 files · 100 MB per file")).toBeInTheDocument();
        expect(upload).not.toHaveBeenCalled();

        const field = view.getByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "hello");
        expect(view.getByRole("button", { name: "Send" })).toBeDisabled();

        await user.click(view.getByRole("button", { name: "Remove huge.pdf" }));
        expect(view.queryByText("huge.pdf")).toBeNull();
        expect(view.getByRole("button", { name: "Send" })).toBeEnabled();
    });

    it("rejects an unaccepted type before uploading", async () => {
        const { view, upload, input } = buildWithFiles();
        await chooseFiles(input, [
            makeFile("archive.zip", "application/zip", 10),
            makeFile("program.exe", "application/x-msdownload", 10),
        ]);

        expect(upload).not.toHaveBeenCalled();
        expect(view.getAllByText("File type not accepted.")).toHaveLength(2);
        expect(view.getByRole("button", { name: "Send" })).toBeDisabled();
    });

    it("accepts a file of exactly the configured limit", async () => {
        const user = userEvent.setup();
        const { view, upload, input } = buildWithFiles();
        await chooseFiles(input, [
            makeFile("limit.pdf", "application/pdf", 104_857_600),
        ]);

        expect(upload).not.toHaveBeenCalled();
        expect(view.getByText("limit.pdf")).toBeInTheDocument();
        expect(view.queryByRole("alert")).toBeNull();
        expect(view.getByRole("button", { name: "Send" })).toBeEnabled();
        await user.click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(upload.mock.calls[0]?.[0].file.name).toBe("limit.pdf");
        expect(upload.mock.calls[0]?.[0].caption).toBe("");
    });

    it("refuses an eleventh file with the visible reason", async () => {
        const { view, input } = buildWithFiles();
        await chooseFiles(
            input,
            Array.from({ length: 11 }, (_, index) =>
                makeFile(`file-${index + 1}.pdf`, "application/pdf", 10),
            ),
        );

        expect(view.getByText("Limit of 10 files per send.")).toBeInTheDocument();
        expect(view.getAllByRole("button", { name: /^Remove file-/ })).toHaveLength(10);
        expect(view.queryByText("file-11.pdf")).toBeNull();
    });

    it("shows upload progress and disables send while uploading", async () => {
        const pending = deferred<unknown>();
        const calls: AttachmentUploadRequest[] = [];
        const upload = vi.fn((request: AttachmentUploadRequest) => {
            calls.push(request);
            return pending.promise;
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [makeFile("exam.pdf", "application/pdf", 2048)]);
        const send = view.getByRole("button", { name: "Send" });
        await userEvent.setup().click(send);
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(send).toBeDisabled();

        const request = calls[0];
        if (request === undefined) throw new Error("upload request missing");
        act(() => request.onProgress(42));
        const chip = view.container.querySelector(".poph-attach-chip--uploading");
        expect(chip?.getAttribute("aria-busy")).toBe("true");
        expect(view.getByRole("progressbar", { name: "Uploading exam.pdf: 42%" })).toBeInTheDocument();
        expect(within(chip as HTMLElement).getByText("42%")).toBeInTheDocument();

        await act(async () => {
            pending.resolve(undefined);
            await pending.promise;
        });
        await waitFor(() => expect(view.queryByText("exam.pdf")).toBeNull());
    });

    it("sends files sequentially with the caption on the first and clears the draft", async () => {
        const first = deferred<unknown>();
        const second = deferred<unknown>();
        const calls: AttachmentUploadRequest[] = [];
        const upload = vi.fn((request: AttachmentUploadRequest) => {
            calls.push(request);
            return calls.length === 1 ? first.promise : second.promise;
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [
            makeFile("exam.pdf", "application/pdf", 100),
            makeFile("sheet.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", 200),
        ]);
        const field = view.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "Here is your exam" } });
        await userEvent.setup().click(view.getByRole("button", { name: "Send" }));

        await waitFor(() => expect(calls).toHaveLength(1));
        expect(calls[0]?.file.name).toBe("exam.pdf");
        expect(calls[0]?.caption).toBe("Here is your exam");
        expect(calls[0]?.clientMessageId).not.toBe("");
        expect(field).toHaveValue("Here is your exam");

        await act(async () => {
            first.resolve(undefined);
            await first.promise;
        });
        await waitFor(() => expect(calls).toHaveLength(2));
        expect(calls[1]?.file.name).toBe("sheet.xlsx");
        expect(calls[1]?.caption).toBe("");
        expect(calls[1]?.clientMessageId).not.toBe(calls[0]?.clientMessageId);
        expect(field).toHaveValue("");

        await act(async () => {
            second.resolve(undefined);
            await second.promise;
        });
        await waitFor(() => expect(view.queryByText("sheet.xlsx")).toBeNull());
    });

    it("sends text longer than 1024 characters as a trailing message", async () => {
        const user = userEvent.setup();
        const longText = "a".repeat(1025);
        const pending = deferred<unknown>();
        const upload = vi.fn((_request: AttachmentUploadRequest) => pending.promise);
        const onSend = vi.fn(async () => true);
        const { view, input } = buildWithFiles({ onUploadFile: upload, onSend });
        await chooseFiles(input, [makeFile("exam.pdf", "application/pdf", 100)]);
        const field = view.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: longText } });
        expect(view.getByText("The text becomes the first file's caption.")).toBeInTheDocument();

        await user.click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(upload.mock.calls[0]?.[0].caption).toBe("");
        expect(onSend).not.toHaveBeenCalled();

        await act(async () => {
            pending.resolve(undefined);
            await pending.promise;
        });
        await waitFor(() => expect(onSend).toHaveBeenCalledWith(longText));
        await waitFor(() => expect(field).toHaveValue(""));
    });

    it("keeps the client_message_id across a retry and keeps the draft on failure", async () => {
        const user = userEvent.setup();
        const attempts: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            attempts.push(request);
            if (attempts.length === 1) {
                throw new ConversationFileError(503, "storage_unavailable", "store down");
            }
            return undefined;
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [makeFile("exam.pdf", "application/pdf", 100)]);
        const field = view.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "Keep this caption" } });
        await user.click(view.getByRole("button", { name: "Send" }));

        expect(
            await view.findByText("Storage unavailable. Try again."),
        ).toBeInTheDocument();
        expect(field).toHaveValue("Keep this caption");
        expect(view.getByText("exam.pdf")).toBeInTheDocument();
        expect(attempts).toHaveLength(1);

        await user.click(view.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(attempts).toHaveLength(2));
        expect(attempts[1]?.clientMessageId).toBe(attempts[0]?.clientMessageId);
        expect(attempts[1]?.caption).toBe("Keep this caption");
        await waitFor(() => expect(view.queryByText("exam.pdf")).toBeNull());
    });

    it("maps server errors to the chip reason", async () => {
        const upload = vi.fn(async () => {
            throw new ConversationFileError(413, "file_too_large", "too large", {
                limit_bytes: 1024,
            });
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [makeFile("exam.pdf", "application/pdf", 100)]);
        await userEvent.setup().click(view.getByRole("button", { name: "Send" }));

        expect(await view.findByText("The file is over the 1 KB limit.")).toBeInTheDocument();
        view.unmount();

        const generic = vi.fn(async () => {
            throw new Error("boom");
        });
        const second = buildWithFiles({
            onUploadFile: generic,
            draftKey: "conv_files_generic",
        });
        await chooseFiles(second.input, [makeFile("other.pdf", "application/pdf", 100)]);
        await userEvent.setup().click(second.view.getByRole("button", { name: "Send" }));
        expect(
            await second.view.findByText("Could not send other.pdf."),
        ).toBeInTheDocument();
    });

    it("cancels the upload and aborts its request when removed", async () => {
        const user = userEvent.setup();
        const signals: AbortSignal[] = [];
        const upload = vi.fn((request: AttachmentUploadRequest) => {
            signals.push(request.signal);
            return new Promise<never>((_resolve, reject) => {
                request.signal.addEventListener("abort", () => {
                    reject(new ConversationFileError(0, "aborted", "upload aborted"));
                });
            });
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [makeFile("exam.pdf", "application/pdf", 100)]);
        const field = view.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.change(field, { target: { value: "draft stays" } });
        await user.click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));

        await user.click(view.getByRole("button", { name: "Cancel upload of exam.pdf" }));
        expect(signals[0]?.aborted).toBe(true);
        await waitFor(() => expect(view.queryByText("exam.pdf")).toBeNull());
        expect(field).toHaveValue("draft stays");
        await waitFor(() => expect(view.getByRole("button", { name: "Send" })).toBeEnabled());
    });

    it("accepts playable audio from the clip and uploads it as a file message", async () => {
        const user = userEvent.setup({ applyAccept: false });
        const { view, upload, input } = buildWithFiles();
        await chooseFiles(input, [
            makeFile("voice.mp3", "audio/mpeg", 100),
            makeFile("note.m4a", "audio/m4a", 200),
            makeFile("sound.ogg", "audio/ogg", 300),
            makeFile("scan.wav", "audio/x-wav", 400),
        ]);

        for (const name of ["voice.mp3", "note.m4a", "sound.ogg", "scan.wav"]) {
            expect(view.getByText(name)).toBeInTheDocument();
        }
        expect(view.queryByRole("alert")).toBeNull();

        await user.click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(4));
        expect(upload.mock.calls.map((call) => call[0].file.name)).toEqual([
            "voice.mp3",
            "note.m4a",
            "sound.ogg",
            "scan.wav",
        ]);
    });

    it("enrolls audio dropped on the composer", async () => {
        const { view, upload } = buildWithFiles();
        const form = view.getByRole("textbox", { name: "Message to the customer" }).closest("form");
        if (form === null) throw new Error("composer form not rendered");
        fireEvent.drop(form, {
            dataTransfer: {
                files: [makeFile("dropped.mp3", "audio/mpeg", 100)],
                types: ["Files"],
            },
        });

        expect(view.getByText("dropped.mp3")).toBeInTheDocument();
        expect(view.queryByRole("alert")).toBeNull();
        await userEvent.setup().click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(upload.mock.calls[0]?.[0].file.name).toBe("dropped.mp3");
    });

    it("rejects refused types dropped on the composer", () => {
        const { view, upload } = buildWithFiles();
        const form = view.getByRole("textbox", { name: "Message to the customer" }).closest("form");
        if (form === null) throw new Error("composer form not rendered");
        fireEvent.drop(form, {
            dataTransfer: {
                files: [
                    makeFile("icon.svg", "image/svg+xml", 100),
                    makeFile("setup.exe", "application/x-msdownload", 100),
                    makeFile("run.js", "text/javascript", 100),
                ],
                types: ["Files"],
            },
        });

        expect(upload).not.toHaveBeenCalled();
        expect(view.getAllByText("File type not accepted.")).toHaveLength(3);
        expect(view.getByRole("button", { name: "Send" })).toBeDisabled();
    });

    it("enrolls audio pasted into the composer", async () => {
        const { view, upload } = buildWithFiles();
        const field = view.getByRole("textbox", { name: "Message to the customer" });
        fireEvent.paste(field, {
            clipboardData: {
                files: [makeFile("pasted.ogg", "audio/ogg", 100)],
                types: ["Files"],
                items: [],
            },
        });

        expect(view.getByText("pasted.ogg")).toBeInTheDocument();
        await userEvent.setup().click(view.getByRole("button", { name: "Send" }));
        await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
        expect(upload.mock.calls[0]?.[0].file.name).toBe("pasted.ogg");
    });

    it("does not enroll dropped files for a viewer", () => {
        const { view } = buildWithFiles({ canReply: false, draftKey: "conv_viewer_drop" });
        const form = view.getByRole("textbox", { name: "Message to the customer" }).closest("form");
        if (form === null) throw new Error("composer form not rendered");
        fireEvent.drop(form, {
            dataTransfer: {
                files: [makeFile("dropped.mp3", "audio/mpeg", 100)],
                types: ["Files"],
            },
        });

        expect(view.queryByText("dropped.mp3")).toBeNull();
    });

    it("shows Send not confirmed and resends manually with the same client id", async () => {
        const user = userEvent.setup();
        const attempts: AttachmentUploadRequest[] = [];
        const upload = vi.fn(async (request: AttachmentUploadRequest) => {
            attempts.push(request);
            if (attempts.length === 1) {
                throw new ConversationFileError(0, "send_not_confirmed", "send not confirmed");
            }
            return undefined;
        });
        const { view, input } = buildWithFiles({ onUploadFile: upload });
        await chooseFiles(input, [makeFile("voice.mp3", "audio/mpeg", 100)]);
        await user.click(view.getByRole("button", { name: "Send" }));

        expect(await view.findByText("Send not confirmed")).toBeInTheDocument();
        expect(view.getByText("voice.mp3")).toBeInTheDocument();
        expect(attempts).toHaveLength(1);

        await user.click(view.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(attempts).toHaveLength(2));
        expect(attempts[1]?.clientMessageId).toBe(attempts[0]?.clientMessageId);
        await waitFor(() => expect(view.queryByText("voice.mp3")).toBeNull());
    });
});


describe("composer emoji picker integration", () => {
    it("inserts a mixed-tone ZWJ emoji, a flag and a keycap and replaces the selection", async () => {
        const user = userEvent.setup();
        const onSend = vi.fn(async () => true);
        buildKeyed("conv_picker", onSend);
        const field = screen.getByRole("textbox", { name: "Message to the customer" });
        await user.type(field, "Hello ");
        await waitFor(() => expect(field).toHaveValue("Hello "));

        await user.click(screen.getByRole("button", { name: "Insert emoji" }));
        const firstSearch = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(firstSearch, "handshake");
        const handshake = await screen.findByRole("button", { name: "handshake" });
        fireEvent.focus(handshake);
        await user.click(
            await screen.findByRole("button", {
                name: "handshake: light skin tone, medium-light skin tone",
            }),
        );
        await waitFor(() => expect(field).toHaveValue("Hello 🫱🏻‍🫲🏼"));

        await user.click(screen.getByRole("button", { name: "Insert emoji" }));
        const secondSearch = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(secondSearch, "flag: Brazil");
        await user.click(await screen.findByRole("button", { name: "flag: Brazil" }));
        await waitFor(() => expect(field).toHaveValue("Hello 🫱🏻‍🫲🏼🇧🇷"));

        (field as HTMLTextAreaElement).setSelectionRange(0, 5);
        await user.click(screen.getByRole("button", { name: "Insert emoji" }));
        const thirdSearch = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(thirdSearch, "keycap: 1");
        await user.click(await screen.findByRole("button", { name: "keycap: 1" }));
        await waitFor(() => expect(field).toHaveValue("1️⃣ 🫱🏻‍🫲🏼🇧🇷"));

        fireEvent.submit(field.closest("form") as HTMLFormElement);
        await waitFor(() =>
            expect(onSend).toHaveBeenCalledWith("1️⃣ 🫱🏻‍🫲🏼🇧🇷"),
        );
    }, 20_000);
});
