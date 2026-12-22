jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import {
    ConversationComposer,
    type ConversationComposerProps,
    type OptimisticMessage,
} from "./ConversationComposer";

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
        optimistic: [],
        onSend: jest.fn(),
        onRetry: jest.fn(),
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
    it("shows the label, placeholder and human hint and sends trimmed text", async () => {
        const onSend = jest.fn();
        const view = await render(
            renderComposer({ draft: "  Hello there  ", onSend }),
        );
        expect(screen.getByText("Message to the customer")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-input").props.placeholder).toBe(
            "Write your reply…",
        );
        expect(screen.getByText("Replying as B Operator.")).toBeTruthy();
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
        expect(
            screen.getByTestId("conversation-composer-input").props.accessibilityState,
        ).toMatchObject({ disabled: true });
        const busy = screen.getByTestId("conversation-composer-send");
        expect(busy.props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(busy);
        expect(onSend).not.toHaveBeenCalled();
        await sending.unmount();
    });

    it("shows the AI assumption hint and send-and-take-over label", async () => {
        const onSend = jest.fn();
        await render(renderComposer({ draft: "Hello", aiActive: true, onSend }));
        expect(screen.getByText("Send and take over pauses the AI assistant.")).toBeTruthy();
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityLabel).toBe("Send and take over");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("shows the read-only reason and blocks the input", async () => {
        const onSend = jest.fn();
        await render(renderComposer({ draft: "Hello", canReply: false, onSend }));
        expect(
            screen.getByTestId("conversation-composer-input").props.accessibilityState,
        ).toMatchObject({ disabled: true });
        expect(
            screen.getByText("You can read and mark as read, but you cannot reply."),
        ).toBeTruthy();
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityState).toMatchObject({ disabled: true });
        await fireEvent.press(send);
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the closed state without send, or with reopen-on-send rules", async () => {
        const closed = await render(
            renderComposer({ closed: true, draft: "Hello" }),
        );
        expect(screen.getByTestId("conversation-composer-input").props.placeholder).toBe(
            "Conversation closed — reopen to reply",
        );
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-input").props.accessibilityState,
        ).toMatchObject({ disabled: true });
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
        expect(screen.getByTestId("conversation-composer-input").props.placeholder).toBe(
            "Closed conversation — write to reopen it",
        );
        expect(
            screen.getByText(
                "Sending reopens the conversation and assigns it to you. The AI does not reply while it is with you.",
            ),
        ).toBeTruthy();
        const send = screen.getByTestId("conversation-composer-send");
        expect(send.props.accessibilityLabel).toBe("Send and reopen");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("shows the counter from 3500 characters, the whatsapp cut warning and the byte limit", async () => {
        const counter = await render(
            renderComposer({ draft: "a".repeat(3500) }),
        );
        expect(screen.getByTestId("conversation-composer-counter").props.children).toBe(
            "3500 of 16384",
        );
        expect(screen.queryByTestId("conversation-composer-whatsapp-warning")).toBeNull();
        await counter.unmount();

        const warning = await render(
            renderComposer({ draft: "a".repeat(4001), channel: "whatsapp" }),
        );
        expect(
            screen.getByTestId("conversation-composer-whatsapp-warning").props.children,
        ).toBe("Above 4000 characters the customer receives the text cut.");
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityState,
        ).toMatchObject({ disabled: false });
        await warning.unmount();

        const site = await render(
            renderComposer({ draft: "a".repeat(4001), channel: "site" }),
        );
        expect(screen.queryByTestId("conversation-composer-whatsapp-warning")).toBeNull();
        await site.unmount();

        const tooLong = await render(
            renderComposer({ draft: "a".repeat(16385) }),
        );
        expect(screen.getByTestId("conversation-composer-too-long").props.children).toBe(
            "The message exceeds the 16 KiB limit and cannot be sent.",
        );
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

    it("shows optimistic bubbles with sending status and retry on failure", async () => {
        const onRetry = jest.fn();
        const sending: OptimisticMessage = {
            id: "out:1",
            text: "Pending hello",
            status: "sending",
        };
        const view = await render(
            renderComposer({ optimistic: [sending], onRetry }),
        );
        expect(screen.getByText("Pending hello")).toBeTruthy();
        expect(screen.getByText("Sending…")).toBeTruthy();
        expect(screen.queryByTestId("conversation-composer-retry-out:1")).toBeNull();
        await view.unmount();

        const failed: OptimisticMessage = {
            id: "out:2",
            text: "Failed hello",
            status: "failed",
        };
        await render(
            renderComposer({
                optimistic: [failed],
                error: "The message was not sent. Try again.",
                onRetry,
            }),
        );
        expect(screen.getByText("Failed hello")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-error").props.children).toBe(
            "The message was not sent. Try again.",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-retry-out:2"));
        expect(onRetry).toHaveBeenCalledWith("out:2");
    });

    it("announces that the conversation was reopened", async () => {
        await render(renderComposer({ reopened: true }));
        expect(
            screen.getByTestId("conversation-composer-reopened").props.children,
        ).toBe("Conversation reopened and assigned to you.");
    });

    it("keeps only the allowed composer top line and renders borderless optimistic bubbles", async () => {
        await render(
            renderComposer({
                conflict: true,
                optimistic: [
                    { id: "out:1", text: "Pending hello", status: "sending" },
                    { id: "out:2", text: "Failed hello", status: "failed" },
                ],
            }),
        );
        const form = screen.getByTestId("conversation-composer-form");
        const formStyle = flattenedStyle(form.props.style);
        expect(formStyle.borderTopWidth).toBe(1);
        expect(formStyle.borderBottomWidth ?? 0).toBe(0);
        expect(positiveBorderWidths(screen.getByTestId("conversation-composer-conflict").props.style)).toEqual(
            [],
        );
        const sending = screen.getByTestId("conversation-composer-optimistic-bubble-out:1");
        expect(positiveBorderWidths(sending.props.style)).toEqual([]);
        expect(flattenedStyle(sending.props.style).backgroundColor).toBe(
            darkTokens.popSuccessSoft,
        );
        const failed = screen.getByTestId("conversation-composer-optimistic-bubble-out:2");
        expect(positiveBorderWidths(failed.props.style)).toEqual([]);
        expect(flattenedStyle(failed.props.style).backgroundColor).toBe(
            darkTokens.popDangerSoft,
        );
    });
});
