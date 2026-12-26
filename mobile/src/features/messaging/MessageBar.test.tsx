jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

jest.mock("@console/components/emoji/emojiData", () => {
    const actual = jest.requireActual("@console/components/emoji/emojiData");
    return {
        ...actual,
        loadEmojiData: jest.fn(),
    };
});

import "../../ui/testMocks";
import type { ReactElement } from "react";
import { useState } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Keyboard, Platform } from "react-native";
import { platform } from "@console/platform";
import {
    loadEmojiData,
    type Emoji,
    type EmojiDataset,
} from "@console/components/emoji/emojiData";
import { I18nProvider, setLocale, translate } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "../../ui/testStyles";
import { MessageBar, type MessageBarProps } from "./MessageBar";
import { MESSAGE_BAR_RESTING_HEIGHT, type MessageSelection } from "./useMessageBar";
import { RECENTS_STORAGE_KEY } from "./emoji/useMobileRecentEmojis";

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/\p{M}/gu, "")
        .toLowerCase();
}

function makeEmoji(input: {
    hexcode: string;
    unicode: string;
    label: string;
    labelPt: string;
    group?: number;
    order: number;
    shortcode?: string;
}): Emoji {
    const codes = input.shortcode === undefined ? [] : [input.shortcode];
    return {
        hexcode: input.hexcode,
        label: input.label,
        labelPt: input.labelPt,
        unicode: input.unicode,
        group: input.group ?? 0,
        order: input.order,
        tags: [],
        skins: [],
        search: normalize([input.label, input.labelPt, ...codes].join(" ")),
        shortcode: input.shortcode ?? "",
    };
}

const THUMBS = makeEmoji({
    hexcode: "1F44D",
    unicode: "👍",
    label: "thumbs up",
    labelPt: "polegar",
    group: 1,
    order: 1,
    shortcode: "thumbsup",
});
const FIXTURE: EmojiDataset = {
    emojis: [THUMBS],
    groups: [{ key: "people-body", label: "people & body", labelPt: "pessoas", order: 1 }],
    byHexcode: new Map([[THUMBS.hexcode, THUMBS]]),
};

function wrap(ui: ReactElement) {
    return (
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>
    );
}

function baseProps(overrides: Partial<MessageBarProps> = {}): MessageBarProps {
    return {
        value: "",
        onChangeText: jest.fn(),
        onSend: jest.fn(),
        sendLabel: "Send",
        ...overrides,
    };
}

function StatefulBar({
    initial = "",
    onSend = jest.fn(),
    onChangeText,
    ...rest
}: Partial<MessageBarProps> & { initial?: string; onChangeText?: (value: string) => void }) {
    const [value, setValue] = useState(initial);
    const [selection, setSelection] = useState<MessageSelection>({
        start: initial.length,
        end: initial.length,
    });
    return (
        <MessageBar
            {...rest}
            value={value}
            selection={selection}
            onChangeText={(next) => {
                setValue(next);
                onChangeText?.(next);
            }}
            onSelectionChange={setSelection}
            onSend={onSend}
            sendLabel={rest.sendLabel ?? "Send"}
        />
    );
}

const originalOS = Platform.OS;

beforeEach(() => {
    setLocale("en-US");
    Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
    platform().storage.removeItem(RECENTS_STORAGE_KEY);
    (loadEmojiData as jest.Mock).mockReset();
    (loadEmojiData as jest.Mock).mockResolvedValue(FIXTURE);
});

afterEach(() => {
    Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
});

describe("MessageBar", () => {
    it("rests at 56 with a 44 field, 22 radius, 44 buttons and no borders", async () => {
        await render(wrap(<MessageBar {...baseProps()} />));
        const bar = screen.getByTestId("message-bar");
        const barStyle = flattenedStyle(bar.props.style);
        expect(barStyle.minHeight).toBe(MESSAGE_BAR_RESTING_HEIGHT);
        expect(barStyle.minHeight).toBeLessThanOrEqual(56);
        expect(barStyle.paddingVertical).toBe(6);
        expect(barStyle.paddingHorizontal).toBe(8);
        expect(barStyle.backgroundColor).toBe("#151719");
        expect(positiveBorderWidths(bar.props.style)).toEqual([]);
        const field = screen.getByTestId("message-bar-field");
        const fieldStyle = flattenedStyle(field.props.style);
        expect(fieldStyle.height).toBe(44);
        expect(fieldStyle.borderRadius).toBe(22);
        expect(fieldStyle.backgroundColor).toBe("#212529");
        expect(positiveBorderWidths(field.props.style)).toEqual([]);
        const emoji = screen.getByTestId("message-bar-emoji");
        expect(emoji.props.accessibilityLabel).toBe(translate("conversation.emojiButton"));
        expect(flattenedStyle(emoji.props.style).width).toBe(44);
        expect(flattenedStyle(emoji.props.style).height).toBe(44);
        const send = screen.getByTestId("message-bar-send");
        expect(send.props.accessibilityState).toEqual({ disabled: true, busy: false });
        expect(flattenedStyle(send.props.style).backgroundColor).not.toBe("#f5a623");
        expect(outlineWidth(send.props.style)).toBe(0);
    });

    it("names send in the three states, turns amber with text and swaps to stop", async () => {
        const onSend = jest.fn();
        const view = await render(
            wrap(<MessageBar {...baseProps({ value: "Hi", onSend, sendLabel: "Send" })} />),
        );
        let send = screen.getByTestId("message-bar-send");
        expect(send.props.accessibilityLabel).toBe("Send");
        expect(send.props.accessibilityState).toEqual({ disabled: false, busy: false });
        expect(flattenedStyle(send.props.style).backgroundColor).toBe("#f5a623");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledTimes(1);
        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({ value: "Hi", onSend, sendLabel: "Send and take over" })}
                />,
            ),
        );
        send = screen.getByTestId("message-bar-send");
        expect(send.props.accessibilityLabel).toBe("Send and take over");
        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({ value: "Hi", onSend, sendLabel: "Send and reopen" })}
                />,
            ),
        );
        expect(screen.getByTestId("message-bar-send").props.accessibilityLabel).toBe(
            "Send and reopen",
        );
        const onStop = jest.fn();
        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "Hi",
                        onSend,
                        stopLabel: "Stop",
                        onStop,
                    })}
                />,
            ),
        );
        expect(screen.queryByTestId("message-bar-send")).toBeNull();
        const stop = screen.getByTestId("message-bar-stop");
        expect(stop.props.accessibilityLabel).toBe("Stop");
        expect(flattenedStyle(stop.props.style).width).toBe(44);
        await fireEvent.press(stop);
        expect(onStop).toHaveBeenCalledTimes(1);
    });

    it("disables send and shows a spinner while sending", async () => {
        const onSend = jest.fn();
        await render(
            wrap(
                <MessageBar
                    {...baseProps({ value: "Hi", onSend, sending: true })}
                />,
            ),
        );
        const send = screen.getByTestId("message-bar-send");
        expect(send.props.accessibilityState).toEqual({ disabled: true, busy: true });
        expect(screen.getByTestId("message-bar-send-spinner")).toBeTruthy();
        await fireEvent.press(send);
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the context line on focus, grows up to six lines and collapses on blur without losing text", async () => {
        const twenty = Array.from({ length: 20 }, (_, index) => `line ${String(index)}`).join("\n");
        const view = await render(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: twenty,
                        contextLine: "Replying as B.",
                    })}
                />,
            ),
        );
        const input = screen.getByTestId("message-bar-input");
        const field = () => flattenedStyle(screen.getByTestId("message-bar-field").props.style);
        expect(field().height).toBe(44);
        expect(screen.queryByTestId("message-bar-context")).toBeNull();
        await fireEvent(input, "focus");
        expect(screen.getByTestId("message-bar-context").props.children).toBe("Replying as B.");
        expect(field().height).toBe(132);
        expect(input.props.scrollEnabled).toBe(true);
        await fireEvent(input, "blur");
        expect(screen.queryByTestId("message-bar-context")).toBeNull();
        expect(field().height).toBe(44);
        expect(screen.getByTestId("message-bar-input").props.value).toBe(twenty);
        expect(screen.getByTestId("message-bar-input").props.scrollEnabled).toBe(false);
        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "one\ntwo",
                        contextLine: "Replying as B.",
                    })}
                />,
            ),
        );
        await fireEvent(screen.getByTestId("message-bar-input"), "focus");
        expect(field().height).toBe(56);
    });

    it("renders notices and errors above the field only when they exist", async () => {
        const onAction = jest.fn();
        const view = await render(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "Hi",
                        notices: [
                            { key: "counter", text: "3500 of 16384", tone: "muted" },
                            { key: "warning", text: "Above 4000 characters", tone: "warning" },
                            {
                                key: "conflict",
                                text: "Conversation changed",
                                tone: "danger",
                                actionLabel: "Reload",
                                onAction,
                            },
                        ],
                        error: "Send failed",
                    })}
                />,
            ),
        );
        expect(screen.getByTestId("message-bar-notice-counter").props.children).toBeTruthy();
        expect(screen.getByText("3500 of 16384")).toBeTruthy();
        expect(screen.getByText("Above 4000 characters")).toBeTruthy();
        expect(screen.getByTestId("message-bar-notice-conflict")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("message-bar-notice-conflict-action"));
        expect(onAction).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("message-bar-error").props.children).toBe("Send failed");
        await view.rerender(wrap(<MessageBar {...baseProps({ value: "Hi" })} />));
        expect(screen.queryByTestId("message-bar-notice-counter")).toBeNull();
        expect(screen.queryByTestId("message-bar-error")).toBeNull();
    });

    it("renders the read-only notice on one line without a field", async () => {
        await render(
            wrap(
                <MessageBar
                    {...baseProps({
                        readOnly: true,
                        readOnlyNotice: "You can read, but you cannot reply.",
                    })}
                />,
            ),
        );
        expect(screen.getByTestId("message-bar-readonly")).toBeTruthy();
        expect(screen.getByText("You can read, but you cannot reply.")).toBeTruthy();
        expect(screen.queryByTestId("message-bar-input")).toBeNull();
        expect(screen.queryByTestId("message-bar-emoji")).toBeNull();
        expect(screen.queryByTestId("message-bar-send")).toBeNull();
    });

    it("sends on Enter only when the keyboard rule enables it and Shift+Enter breaks the line", async () => {
        const onSend = jest.fn();
        const view = await render(
            wrap(
                <MessageBar {...baseProps({ value: "Hi", onSend, submitOnEnter: false })} />,
            ),
        );
        await fireEvent(screen.getByTestId("message-bar-input"), "keyPress", {
            nativeEvent: { key: "Enter" },
        });
        expect(onSend).not.toHaveBeenCalled();
        await view.rerender(
            wrap(
                <MessageBar {...baseProps({ value: "Hi", onSend, submitOnEnter: true })} />,
            ),
        );
        const input = screen.getByTestId("message-bar-input");
        await fireEvent(input, "keyPress", {
            nativeEvent: { key: "Enter", shiftKey: true },
        });
        expect(onSend).not.toHaveBeenCalled();
        await fireEvent(input, "keyPress", { nativeEvent: { key: "Enter" } });
        expect(onSend).toHaveBeenCalledTimes(1);
    });

    it("keeps focus and the keyboard when sending", async () => {
        const onSend = jest.fn();
        const dismiss = jest.spyOn(Keyboard, "dismiss").mockImplementation(() => undefined);
        try {
            await render(
                wrap(
                    <MessageBar
                        {...baseProps({
                            value: "Hi",
                            onSend,
                            contextLine: "Replying as B.",
                        })}
                    />,
                ),
            );
            await fireEvent(screen.getByTestId("message-bar-input"), "focus");
            await fireEvent.press(screen.getByTestId("message-bar-send"));
            expect(onSend).toHaveBeenCalledTimes(1);
            expect(dismiss).not.toHaveBeenCalled();
            expect(screen.getByTestId("message-bar-context")).toBeTruthy();
        } finally {
            dismiss.mockRestore();
        }
    });

    it("loads emoji data only on first open, inserts at the cursor, keeps the sheet open and restores focus after the modal closes", async () => {
        const onChangeText = jest.fn();
        const view = await render(
            wrap(
                <StatefulBar
                    initial="hello"
                    onChangeText={onChangeText}
                    contextLine="Replying as B."
                />,
            ),
        );
        expect(loadEmojiData).not.toHaveBeenCalled();
        const input = screen.getByTestId("message-bar-input");
        await fireEvent(input, "selectionChange", {
            nativeEvent: { selection: { start: 2, end: 2 } },
        });
        await fireEvent.press(screen.getByTestId("message-bar-emoji"));
        expect(loadEmojiData).toHaveBeenCalledTimes(1);
        await waitFor(() =>
            expect(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍")).toBeTruthy(),
        );
        expect(screen.getByTestId("emoji-sheet")).toBeTruthy();
        const modal = view.container.queryAll(
            (node) => typeof node.props.onDismiss === "function",
        )[0];
        expect(modal).toBeTruthy();
        await fireEvent.press(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍"));
        expect(onChangeText).toHaveBeenCalledWith("he👍llo");
        expect(screen.getByTestId("emoji-sheet")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("emoji-sheet-close"));
        await waitFor(() => expect(screen.queryByTestId("emoji-sheet")).toBeNull());
        expect(screen.queryByTestId("message-bar-context")).toBeNull();
        await act(async () => {
            modal.props.onDismiss();
        });
        await waitFor(() =>
            expect(screen.getByTestId("message-bar-input").props.selection).toEqual({
                start: 4,
                end: 4,
            }),
        );
        expect(screen.getByTestId("message-bar-context")).toBeTruthy();
        expect(screen.getByTestId("message-bar-input").props.value).toBe("he👍llo");
    });

    it("deletes one whole compound emoji from the sheet", async () => {
        const family = "👨‍👩‍👧‍👦";
        const onChangeText = jest.fn();
        await render(
            wrap(<StatefulBar initial={`hi${family}`} onChangeText={onChangeText} />),
        );
        await fireEvent.press(screen.getByTestId("message-bar-emoji"));
        await waitFor(() =>
            expect(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("emoji-sheet-delete"));
        expect(onChangeText).toHaveBeenCalledWith("hi");
        expect(screen.getByTestId("emoji-sheet")).toBeTruthy();
    });

    it("adds the clip button at the resting height and sends with attachments alone", async () => {
        const onAttach = jest.fn();
        const onSend = jest.fn();
        const view = await render(
            wrap(
                <MessageBar
                    {...baseProps({
                        onAttach,
                        attachLabel: "Attach file",
                        attachTestID: "bar-attach",
                    })}
                />,
            ),
        );
        expect(flattenedStyle(screen.getByTestId("message-bar").props.style).minHeight).toBe(
            MESSAGE_BAR_RESTING_HEIGHT,
        );
        const attach = screen.getByTestId("bar-attach");
        expect(attach.props.accessibilityLabel).toBe("Attach file");
        expect(attach.props.accessibilityState).toEqual({ disabled: false, busy: false });
        expect(flattenedStyle(attach.props.style).width).toBe(44);
        expect(flattenedStyle(attach.props.style).height).toBe(44);
        expect(positiveBorderWidths(attach.props.style)).toEqual([]);
        await fireEvent.press(attach);
        expect(onAttach).toHaveBeenCalledTimes(1);

        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "",
                        canSend: true,
                        hasAttachments: true,
                        onSend,
                    })}
                />,
            ),
        );
        const send = screen.getByTestId("message-bar-send");
        expect(send.props.accessibilityState).toEqual({ disabled: false, busy: false });
        expect(flattenedStyle(send.props.style).backgroundColor).toBe("#f5a623");
        await fireEvent.press(send);
        expect(onSend).toHaveBeenCalledTimes(1);

        await view.rerender(
            wrap(<MessageBar {...baseProps({ value: "", hasAttachments: false })} />),
        );
        expect(screen.getByTestId("message-bar-send").props.accessibilityState).toEqual({
            disabled: true,
            busy: false,
        });

        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({
                        attachLabel: "Attachments cannot be sent yet",
                        attachDisabled: true,
                    })}
                />,
            ),
        );
        const blocked = screen.getByTestId("message-bar-attach");
        expect(blocked.props.accessibilityLabel).toBe("Attachments cannot be sent yet");
        expect(blocked.props.accessibilityState).toEqual({ disabled: true, busy: false });
    });
});

describe("MessageBar reply focus", () => {
    it("focuses the field when focusRequest changes", async () => {
        const view = await render(
            wrap(
                <MessageBar
                    {...baseProps({ value: "Hello", contextLine: "Replying as B Operator" })}
                />,
            ),
        );
        expect(screen.queryByTestId("message-bar-context")).toBeNull();
        await view.rerender(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "Hello",
                        contextLine: "Replying as B Operator",
                        focusRequest: "msg_1",
                    })}
                />,
            ),
        );
        expect(screen.getByTestId("message-bar-context")).toBeTruthy();
        await view.unmount();
        const locked = await render(
            wrap(
                <MessageBar
                    {...baseProps({
                        value: "Hello",
                        contextLine: "Read only",
                        readOnly: true,
                        focusRequest: "msg_2",
                    })}
                />,
            ),
        );
        expect(screen.queryByTestId("message-bar-context")).toBeNull();
        await locked.unmount();
    });
});
