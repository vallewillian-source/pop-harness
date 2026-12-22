jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen, within } from "@testing-library/react-native";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { ConversationComposer, type ConversationComposerProps } from "./ConversationComposer";

function renderComposer(
    overrides: Partial<ConversationComposerProps> = {},
): ReactElement {
    const props: ConversationComposerProps = {
        draft: "",
        onDraftChange: jest.fn(),
        canReply: true,
        closed: false,
        reopenOnSend: false,
        aiActive: false,
        actorName: "B Operator",
        sending: false,
        error: null,
        conflict: false,
        onReload: jest.fn(),
        channel: "whatsapp",
        onSend: jest.fn(),
        reopened: false,
        ...overrides,
    };
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationComposer {...props} />
            </I18nProvider>
        </ThemeProvider>
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("ConversationComposer", () => {
    it("adopts the resting MessageBar with a 56 bar, 44 field and 44 buttons without borders", async () => {
        await render(renderComposer({ draft: "Hello" }));
        const bar = screen.getByTestId("conversation-composer");
        const barStyle = flattenedStyle(bar.props.style);
        expect(barStyle.minHeight).toBe(56);
        expect(barStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(positiveBorderWidths(bar.props.style)).toEqual([]);
        const field = screen.getByTestId("conversation-composer-field");
        const fieldStyle = flattenedStyle(field.props.style);
        expect(fieldStyle.height).toBe(44);
        expect(fieldStyle.borderRadius).toBe(22);
        expect(positiveBorderWidths(field.props.style)).toEqual([]);
        const emoji = screen.getByTestId("conversation-composer-emoji");
        expect(emoji.props.accessibilityLabel).toBe("Insert emoji");
        expect(flattenedStyle(emoji.props.style).width).toBe(44);
        const send = screen.getByTestId("conversation-composer-send");
        expect(flattenedStyle(send.props.style).width).toBe(44);
        expect(flattenedStyle(send.props.style).height).toBe(44);
    });

    it("shows the context line only on focus and sends trimmed text", async () => {
        const onSend = jest.fn();
        const view = await render(
            renderComposer({ draft: "  Hello there  ", onSend }),
        );
        const input = screen.getByTestId("conversation-composer-input");
        expect(input.props.placeholder).toBe("Write your reply…");
        expect(screen.queryByTestId("conversation-composer-context")).toBeNull();
        expect(screen.queryByText("Replying as B Operator.")).toBeNull();
        await fireEvent(input, "focus");
        expect(screen.getByTestId("conversation-composer-context").props.children).toBe(
            "Replying as B Operator.",
        );
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityState).toMatchObject({ disabled: false });
        expect(send.props.accessibilityLabel).toBe("Send");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledWith("Hello there");
        expect(onSend).toHaveBeenCalledTimes(1);
        await view.unmount();
    });

    it("disables sending while the draft is empty or sending", async () => {
        const onSend = jest.fn();
        const empty = await render(renderComposer({ draft: "   ", onSend }));
        const idle = screen.getByTestId("conversation-composer-send");
        expect(idle.props.accessibilityState).toMatchObject({ disabled: true });
        await fireEvent.press(idle);
        expect(onSend).not.toHaveBeenCalled();
        await empty.unmount();

        const sending = await render(
            renderComposer({ draft: "Hello", sending: true, onSend }),
        );
        const busy = screen.getByTestId("conversation-composer-send");
        expect(busy.props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(busy);
        expect(onSend).not.toHaveBeenCalled();
        await sending.unmount();
    });

    it("shows the AI assumption context and send-and-take-over label on focus", async () => {
        const onSend = jest.fn();
        await render(renderComposer({ draft: "Hello", aiActive: true, onSend }));
        await fireEvent(screen.getByTestId("conversation-composer-input"), "focus");
        expect(screen.getByTestId("conversation-composer-context").props.children).toBe(
            "Send and take over pauses the AI assistant.",
        );
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityLabel).toBe("Send and take over");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("shows the read-only notice on one line without a field", async () => {
        const onSend = jest.fn();
        await render(renderComposer({ draft: "Hello", canReply: false, onSend }));
        expect(screen.getByTestId("conversation-composer-readonly")).toBeTruthy();
        expect(
            screen.getByText("You can read and mark as read, but you cannot reply."),
        ).toBeTruthy();
        expect(screen.queryByTestId("conversation-composer-input")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-send")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-emoji")).toBeNull();
    });

    it("shows the closed notice without a field, or reopens on send", async () => {
        const closed = await render(
            renderComposer({ closed: true, draft: "Hello" }),
        );
        expect(screen.getByTestId("conversation-composer-readonly")).toBeTruthy();
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeTruthy();
        expect(screen.queryByTestId("conversation-composer-input")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-send")).toBeNull();
        await closed.unmount();

        const onSend = jest.fn();
        await render(
            renderComposer({
                closed: true,
                reopenOnSend: true,
                draft: "Hello",
                onSend,
            }),
        );
        const input = screen.getByTestId("conversation-composer-input");
        expect(input.props.placeholder).toBe("Closed conversation — write to reopen it");
        await fireEvent(input, "focus");
        expect(screen.getByTestId("conversation-composer-context").props.children).toBe(
            "Sending reopens the conversation and assigns it to you. The AI does not reply while it is with you.",
        );
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityLabel).toBe("Send and reopen");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("shows the counter from 3500 characters, the whatsapp cut warning and the byte limit", async () => {
        const counter = await render(renderComposer({ draft: "a".repeat(3500) }));
        expect(
            within(screen.getByTestId("conversation-composer-counter")).getByText(
                "3500 of 16384",
            ),
        ).toBeTruthy();
        expect(screen.queryByTestId("conversation-composer-whatsapp-warning")).toBeNull();
        await counter.unmount();

        const warning = await render(
            renderComposer({ draft: "a".repeat(4001), channel: "whatsapp" }),
        );
        expect(
            within(screen.getByTestId("conversation-composer-whatsapp-warning")).getByText(
                "Above 4000 characters the customer receives the text cut.",
            ),
        ).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityState,
        ).toMatchObject({ disabled: false });
        await warning.unmount();

        const site = await render(
            renderComposer({ draft: "a".repeat(4001), channel: "site" }),
        );
        expect(screen.queryByTestId("conversation-composer-whatsapp-warning")).toBeNull();
        await site.unmount();

        const tooLong = await render(renderComposer({ draft: "a".repeat(16385) }));
        expect(
            within(screen.getByTestId("conversation-composer-too-long")).getByText(
                "The message exceeds the 16 KiB limit and cannot be sent.",
            ),
        ).toBeTruthy();
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityState).toMatchObject({ disabled: true });
        await fireEvent.press(send);
    });

    it("shows the version conflict banner and reloads", async () => {
        const onReload = jest.fn();
        await render(
            renderComposer({ conflict: true, draft: "Kept draft", onReload }),
        );
        expect(
            screen.getByText("This conversation changed. Reload to continue."),
        ).toBeTruthy();
        expect(screen.getByText("Draft kept")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-composer-reload"));
        expect(onReload).toHaveBeenCalledTimes(1);
    });

    it("shows the send error above the field", async () => {
        await render(
            renderComposer({
                draft: "Hello",
                error: "The message was not sent. Try again.",
            }),
        );
        expect(screen.getByTestId("conversation-composer-error").props.children).toBe(
            "The message was not sent. Try again.",
        );
    });

    it("announces that the conversation was reopened", async () => {
        await render(renderComposer({ draft: "Hello", reopened: true }));
        expect(
            within(screen.getByTestId("conversation-composer-reopened")).getByText(
                "Conversation reopened and assigned to you.",
            ),
        ).toBeTruthy();
    });

    it("renders borderless form, conflict notice and notices", async () => {
        await render(
            renderComposer({
                conflict: true,
                draft: "a".repeat(4001),
            }),
        );
        const form = screen.getByTestId("conversation-composer-form");
        const formStyle = flattenedStyle(form.props.style);
        expect(formStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(positiveBorderWidths(form.props.style)).toEqual([]);
        const conflict = screen.getByTestId("conversation-composer-conflict");
        expect(positiveBorderWidths(conflict.props.style)).toEqual([]);
        expect(flattenedStyle(conflict.props.style).backgroundColor).toBe(
            darkTokens.popWarnSoft,
        );
        expect(
            positiveBorderWidths(
                screen.getByTestId("conversation-composer-whatsapp-warning").props.style,
            ),
        ).toEqual([]);
    });
});
