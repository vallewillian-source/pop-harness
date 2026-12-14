import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConversationComposer, shouldSendOnEnter } from "./ConversationComposer";
import { resetDrafts } from "./useDrafts";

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

    it("shows attach disabled with the reason", () => {
        const { view } = build();
        expect(view.container.querySelector('input[type="file"]')).toBeNull();
        const attach = screen.getByRole("button", {
            name: "Attachments cannot be sent yet",
        });
        expect(attach).toBeDisabled();
        expect(screen.getByRole("note")).toHaveTextContent(
            "Attachments cannot be sent yet",
        );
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
