jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

jest.mock("@console/components/emoji/emojiData", () => {
    const actual = jest.requireActual("@console/components/emoji/emojiData");
    return {
        ...actual,
        loadEmojiData: jest.fn(),
    };
});

import "../../../ui/testMocks";
import { useState } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { platform } from "@console/platform";
import {
    loadEmojiData,
    type Emoji,
    type EmojiDataset,
} from "@console/components/emoji/emojiData";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { MESSAGE_BAR_RESTING_HEIGHT, RECENTS_STORAGE_KEY } from "../../messaging";
import { InternalComposer } from "./InternalComposer";

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/\p{M}/gu, "")
        .toLowerCase();
}

const THUMBS: Emoji = {
    hexcode: "1F44D",
    label: "thumbs up",
    labelPt: "polegar",
    unicode: "👍",
    group: 1,
    order: 1,
    tags: [],
    skins: [],
    search: normalize("thumbs up polegar thumbsup"),
    shortcode: "thumbsup",
};

const FIXTURE: EmojiDataset = {
    emojis: [THUMBS],
    groups: [{ key: "people-body", label: "people & body", labelPt: "pessoas", order: 1 }],
    byHexcode: new Map([[THUMBS.hexcode, THUMBS]]),
};

function Harness({
    initial = "",
    sending = false,
    readOnly = false,
    error = null,
    onSend,
}: {
    initial?: string;
    sending?: boolean;
    readOnly?: boolean;
    error?: string | null;
    onSend: (text: string) => void;
}) {
    const [value, setValue] = useState(initial);
    return (
        <ThemeProvider>
            <I18nProvider>
                <InternalComposer
                    value={value}
                    onChange={setValue}
                    onSend={(text) => {
                        onSend(text);
                        setValue("");
                    }}
                    sending={sending}
                    readOnly={readOnly}
                    placeholder="Internal message to Leo…"
                    error={error}
                />
            </I18nProvider>
        </ThemeProvider>
    );
}

beforeEach(() => {
    setLocale("en-US");
    platform().storage.removeItem(RECENTS_STORAGE_KEY);
    (loadEmojiData as jest.Mock).mockReset();
    (loadEmojiData as jest.Mock).mockResolvedValue(FIXTURE);
});

afterEach(() => {
    setLocale("en-US");
});

describe("InternalComposer", () => {
    it("rests at 56 with a 44 field, no borders and the message bar surface", async () => {
        await render(<Harness onSend={jest.fn()} />);
        const bar = screen.getByTestId("internal-composer");
        const barStyle = flattenedStyle(bar.props.style);
        expect(barStyle.minHeight).toBe(MESSAGE_BAR_RESTING_HEIGHT);
        expect(barStyle.minHeight).toBeLessThanOrEqual(56);
        expect(barStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        const field = screen.getByTestId("internal-composer-field");
        expect(flattenedStyle(field.props.style).height).toBe(44);
        expect(flattenedStyle(field.props.style).borderRadius).toBe(22);
        expect(flattenedStyle(screen.getByTestId("internal-composer-emoji").props.style).width).toBe(
            44,
        );
    });

    it("sends the trimmed text and clears the field", async () => {
        const onSend = jest.fn();
        await render(<Harness onSend={onSend} />);
        expect(screen.getByTestId("internal-send").props.accessibilityState).toMatchObject({
            disabled: true,
        });
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "  On my way  ");
        await fireEvent.press(screen.getByTestId("internal-send"));
        expect(onSend).toHaveBeenCalledWith("On my way");
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });

    it("sends on Enter and keeps Shift+Enter as a line break", async () => {
        const onSend = jest.fn();
        await render(<Harness onSend={onSend} />);
        const input = screen.getByTestId("internal-composer-input");
        await fireEvent.changeText(input, "Hello");
        await fireEvent(input, "keyPress", { nativeEvent: { key: "Enter", shiftKey: true } });
        expect(onSend).not.toHaveBeenCalled();
        await fireEvent(input, "keyPress", { nativeEvent: { key: "Enter" } });
        expect(onSend).toHaveBeenCalledWith("Hello");
    });

    it("does not send twice while a send is pending", async () => {
        const onSend = jest.fn();
        await render(<Harness initial="Hello" sending onSend={onSend} />);
        const send = screen.getByTestId("internal-send");
        expect(send.props.accessibilityState).toMatchObject({ disabled: true, busy: true });
        await fireEvent.press(send);
        expect(onSend).not.toHaveBeenCalled();
    });

    it("shows the read-only reason on one line without a field", async () => {
        const onSend = jest.fn();
        await render(<Harness initial="Hello" readOnly onSend={onSend} />);
        expect(screen.getByTestId("internal-composer-readonly")).toBeTruthy();
        expect(
            screen.getByText("Your profile reads the internal conversations, without sending messages."),
        ).toBeTruthy();
        expect(screen.queryByTestId("internal-composer-input")).toBeNull();
        expect(screen.queryByTestId("internal-send")).toBeNull();
        expect(screen.queryByTestId("internal-composer-emoji")).toBeNull();
        expect(onSend).not.toHaveBeenCalled();
        expect(flattenedStyle(screen.getByTestId("internal-composer").props.style).minHeight).toBe(56);
    });

    it("shows the send error above the field", async () => {
        await render(
            <Harness
                initial="Hello"
                error="Could not send the message."
                onSend={() => undefined}
            />,
        );
        expect(screen.getByTestId("internal-composer-error")).toBeTruthy();
        expect(screen.getByText("Could not send the message.")).toBeTruthy();
    });

    it("inserts an emoji in the middle of the text", async () => {
        await render(<Harness onSend={jest.fn()} />);
        const input = screen.getByTestId("internal-composer-input");
        await fireEvent.changeText(input, "hello");
        await fireEvent(input, "selectionChange", {
            nativeEvent: { selection: { start: 2, end: 2 } },
        });
        await fireEvent.press(screen.getByTestId("internal-composer-emoji"));
        await waitFor(() =>
            expect(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍"));
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("he👍llo");
        await fireEvent.press(screen.getByTestId("emoji-sheet-close"));
        await waitFor(() => expect(screen.queryByTestId("emoji-sheet")).toBeNull());
    });
});
