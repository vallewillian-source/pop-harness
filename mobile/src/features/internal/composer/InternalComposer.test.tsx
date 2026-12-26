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
jest.mock("expo-document-picker", () => ({
    getDocumentAsync: jest.fn(),
}));

import "../../../ui/testMocks";
import { useState } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as DocumentPicker from "expo-document-picker";
import { platform } from "@console/platform";
import type { AttachmentUploadHandler } from "../../messaging/AttachmentTray";
import {
    loadEmojiData,
    type Emoji,
    type EmojiDataset,
} from "@console/components/emoji/emojiData";
import type { ReplyTarget } from "@console/replies/types";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { MESSAGE_BAR_RESTING_HEIGHT, RECENTS_STORAGE_KEY } from "../../messaging";
import { InternalComposer } from "./InternalComposer";

const REPLY_TARGET: ReplyTarget = {
    message_id: "msg_quote",
    author: { kind: "member", id: "user:leo", name: "Leo Mendes", participant_number: null },
    kind: "text",
    text: "Question for the team",
    duration_ms: null,
    file_name: null,
    protected: false,
    thumbnail: null,
};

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

const getDocumentAsync = DocumentPicker.getDocumentAsync as jest.Mock;

function Harness({
    initial = "",
    sending = false,
    readOnly = false,
    error = null,
    onSend,
    orgId,
    conversationId,
    onUploadFile,
    replyTarget = null,
    onCancelReply,
    onReplyConsumed,
}: {
    initial?: string;
    sending?: boolean;
    readOnly?: boolean;
    error?: string | null;
    onSend: (text: string) => void;
    orgId?: string;
    conversationId?: string;
    onUploadFile?: AttachmentUploadHandler;
    replyTarget?: ReplyTarget | null;
    onCancelReply?: () => void;
    onReplyConsumed?: (messageId: string) => void;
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
                    orgId={orgId}
                    conversationId={conversationId}
                    onUploadFile={onUploadFile}
                    replyTarget={replyTarget}
                    onCancelReply={onCancelReply}
                    onReplyConsumed={onReplyConsumed}
                    currentMemberId="user:me"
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
    getDocumentAsync.mockReset();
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

    it("enables the clip only when the conversation accepts files", async () => {
        const view = await render(
            <Harness
                onSend={jest.fn()}
                orgId="org_1"
                conversationId="conv_d"
                onUploadFile={jest.fn(async () => undefined)}
            />,
        );
        const attach = screen.getByTestId("internal-composer-attach");
        expect(attach.props.accessibilityLabel).toBe("Attach file");
        expect(attach.props.accessibilityState).toEqual({ disabled: false, busy: false });
        expect(flattenedStyle(attach.props.style).width).toBe(44);
        expect(flattenedStyle(attach.props.style).height).toBe(44);
        expect(
            flattenedStyle(screen.getByTestId("internal-composer").props.style).minHeight,
        ).toBe(MESSAGE_BAR_RESTING_HEIGHT);
        await view.unmount();

        await render(<Harness onSend={jest.fn()} />);
        const blocked = screen.getByTestId("internal-composer-attach");
        expect(blocked.props.accessibilityLabel).toBe("Attachments cannot be sent yet");
        expect(blocked.props.accessibilityState).toEqual({ disabled: true, busy: false });
        await fireEvent.press(blocked);
        expect(getDocumentAsync).not.toHaveBeenCalled();

        await render(<Harness onSend={jest.fn()} readOnly />);
        expect(screen.queryByTestId("internal-composer-attach")).toBeNull();
    });

    it("shows the reply banner above the bar and keeps the text when cancelling", async () => {
        const onCancelReply = jest.fn();
        await render(
            <Harness
                initial="Typed reply"
                onSend={jest.fn()}
                replyTarget={REPLY_TARGET}
                onCancelReply={onCancelReply}
            />,
        );
        const banner = screen.getByTestId("internal-composer-reply-banner");
        expect(banner).toBeTruthy();
        expect(screen.getByTestId("internal-composer-reply-banner-quote").props.accessibilityLabel).toBe(
            "In reply to Leo Mendes: Question for the team. Go to the original message",
        );
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("Typed reply");
        await fireEvent.press(screen.getByTestId("internal-composer-reply-banner-cancel"));
        expect(onCancelReply).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("Typed reply");
        expect(flattenedStyle(banner.props.style).minHeight).toBe(60);
    });

    it("sends the citation only on the first of several files", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "first.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/first.pdf",
                    lastModified: 1,
                },
                {
                    name: "second.pdf",
                    size: 2048,
                    mimeType: "application/pdf",
                    uri: "content://documents/second.pdf",
                    lastModified: 2,
                },
            ],
        });
        const onUploadFile = jest.fn(async (_request: unknown) => undefined);
        const onReplyConsumed = jest.fn();
        const onSend = jest.fn();
        await render(
            <Harness
                initial="Caption"
                onSend={onSend}
                orgId="org_1"
                conversationId="conv_d"
                onUploadFile={onUploadFile}
                replyTarget={REPLY_TARGET}
                onReplyConsumed={onReplyConsumed}
            />,
        );
        await fireEvent.press(screen.getByTestId("internal-composer-attach"));
        await waitFor(() => expect(screen.getByText("first.pdf")).toBeTruthy());
        expect(screen.getByText("second.pdf")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() => expect(onUploadFile).toHaveBeenCalledTimes(2));
        expect(onUploadFile.mock.calls[0]?.[0]).toMatchObject({
            file: expect.objectContaining({ name: "first.pdf" }),
            replyToMessageId: "msg_quote",
            caption: "Caption",
        });
        expect(onUploadFile.mock.calls[1]?.[0]).toMatchObject({
            file: expect.objectContaining({ name: "second.pdf" }),
            replyToMessageId: null,
            caption: "",
        });
        expect(onReplyConsumed).toHaveBeenCalledTimes(1);
        expect(onReplyConsumed).toHaveBeenCalledWith("msg_quote");
        expect(onSend).not.toHaveBeenCalled();
    });

    it("picks a file and sends the internal text as its caption", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "notes.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/notes.pdf",
                    lastModified: 1,
                },
            ],
        });
        const onUploadFile = jest.fn(async () => undefined);
        const onSend = jest.fn();
        await render(
            <Harness
                onSend={onSend}
                orgId="org_1"
                conversationId="conv_d"
                onUploadFile={onUploadFile}
            />,
        );
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Internal caption");
        await fireEvent.press(screen.getByTestId("internal-composer-attach"));
        await waitFor(() => expect(screen.getByText("notes.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() => expect(onUploadFile).toHaveBeenCalledTimes(1));
        expect(onUploadFile).toHaveBeenCalledWith(
            expect.objectContaining({
                file: expect.objectContaining({ name: "notes.pdf" }),
                clientMessageId: expect.stringMatching(/^cmsg_/),
                caption: "Internal caption",
            }),
        );
        expect(onSend).not.toHaveBeenCalled();
        await waitFor(() => expect(screen.queryByText("notes.pdf")).toBeNull());
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });
});
