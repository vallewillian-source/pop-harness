jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { ConversationMessage } from "@console/api/conversation";
import { setToken } from "@console/api/client";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { clearImageSizeCache, IMAGE_GAP } from "../attachments/imageLayout";
import { parseMessageAttachments } from "../attachments";
import { UNSUPPORTED_HISTORY_TEXTS, catalogText } from "@console/media/mediaText";
import { ConversationMessageItem, StreamingMessageRow } from "./ConversationMessage";

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "Hello",
        attachments: null,
        turn_id: null,
        created_at: new Date(2026, 0, 15, 12, 32).getTime(),
        ...overrides,
    };
}

function renderMessage(
    value: ConversationMessage,
    overrides: Partial<Parameters<typeof ConversationMessageItem>[0]> = {},
) {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ConversationMessageItem
                    message={value}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana Paula"
                    agentName="Bia"
                    actorName="Marina Souza"
                    channel="whatsapp"
                    locale="en-US"
                    {...overrides}
                />
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    setToken(null);
    clearImageSizeCache();
});

afterEach(() => {
    setToken(null);
});

describe("ConversationMessageItem", () => {
    it("keeps the inner bubble within the column and truncates long authors on one line", async () => {
        const longAuthor = "A".repeat(60);
        await renderMessage(message({ id: "msg_long", text: "Short text" }), {
            clientName: longAuthor,
        });
        const container = screen.getByTestId("conversation-message-container-msg_long");
        expect(flattenedStyle(container.props.style)).toMatchObject({
            maxWidth: "84%",
            minWidth: 0,
        });
        const bubble = screen.getByTestId("conversation-message-bubble-msg_long");
        expect(flattenedStyle(bubble.props.style)).toMatchObject({
            maxWidth: "100%",
            minWidth: 0,
            backgroundColor: darkTokens.popSurfaceCard,
        });
        const author = screen.getByTestId("conversation-message-author-msg_long");
        expect(author.props.children).toBe(longAuthor);
        expect(author.props.numberOfLines).toBe(1);
        expect(flattenedStyle(author.props.style)).toMatchObject({
            flexShrink: 1,
            minWidth: 0,
        });
        const authorRow = author.parent;
        expect(flattenedStyle(authorRow?.props.style)).toMatchObject({
            minWidth: 0,
            maxWidth: "100%",
        });
    });

    it("puts an image caption below the image at the image width", async () => {
        await renderMessage(
            message({
                id: "msg_image",
                text: "A caption for the photo",
                attachments: [
                    {
                        id: "att_img",
                        name: "photo.png",
                        mime: "image/png",
                        size_bytes: 2048,
                        url: null,
                    },
                ],
            }),
        );
        const bubble = screen.getByTestId("conversation-message-bubble-msg_image");
        expect(flattenedStyle(bubble.props.style)).toMatchObject({
            paddingHorizontal: 0,
            paddingVertical: 0,
            gap: 0,
            maxWidth: "100%",
            minWidth: 0,
        });
        await fireEvent(screen.getByTestId("attachment-image-att_img"), "load", {
            nativeEvent: { source: { width: 400, height: 300 } },
        });
        expect(screen.getByTestId("attachment-image-att_img")).toBeTruthy();
        const caption = screen.getByTestId("attachment-caption-att_img");
        expect(caption).toBeTruthy();
        expect(screen.getByTestId("conversation-message-text-msg_image")).toBeTruthy();
        expect(flattenedStyle(caption.props.style).width).toBe(240);
        const captionParent = caption.parent;
        const imageCard = screen.getByTestId("attachment-image-card-att_img");
        expect(captionParent).toBe(imageCard.parent);
        expect(screen.queryByTestId("attachment-name-att_img")).toBeNull();
    });

    it("renders two images stacked with 4 between them and a mixed PDF attachment", async () => {
        await renderMessage(
            message({
                id: "msg_mixed",
                text: "Mixed attachments",
                attachments: [
                    {
                        id: "att_one",
                        name: "one.png",
                        mime: "image/png",
                        size_bytes: 1000,
                        url: null,
                    },
                    {
                        id: "att_two",
                        name: "two.png",
                        mime: "image/png",
                        size_bytes: 2000,
                        url: null,
                    },
                    {
                        id: "att_pdf",
                        name: "exam.pdf",
                        mime: "application/pdf",
                        size_bytes: 4096,
                        url: null,
                    },
                ],
            }),
        );
        expect(screen.getByTestId("attachment-image-card-att_one")).toBeTruthy();
        expect(screen.getByTestId("attachment-image-card-att_two")).toBeTruthy();
        expect(screen.getByTestId("attachment-file-att_pdf")).toBeTruthy();
        expect(screen.getByTestId("attachment-download-att_pdf")).toBeTruthy();
        expect(screen.queryByTestId("attachment-download-att_one")).toBeNull();
        expect(screen.queryByTestId("attachment-download-att_two")).toBeNull();
        const stack = screen.getByTestId("attachment-image-card-att_one").parent;
        expect(flattenedStyle(stack?.props.style)).toMatchObject({
            gap: IMAGE_GAP,
            padding: 4,
        });
        expect(screen.getByTestId("attachment-caption-att_one")).toBeTruthy();
    });

    it("keeps author names in one line for group members and assistant messages", async () => {
        const groupName = "Group member with a very long display name ".repeat(2).trim();
        await renderMessage(
            message({
                id: "msg_human",
                direction: "out",
                role: "assistant",
                origin: "human",
                author_name: groupName,
                text: "Human reply",
            }),
            { channel: null },
        );
        const author = screen.getByTestId("conversation-message-author-msg_human");
        expect(author.props.children).toBe(groupName);
        expect(author.props.numberOfLines).toBe(1);
        expect(screen.getByTestId("conversation-message-bubble-msg_human")).toBeTruthy();
    });

    it("contains the streaming bubble inside the column", async () => {
        await render(
            <ThemeProvider>
                <I18nProvider>
                    <StreamingMessageRow
                        orgId="org_1"
                        agentName={"B".repeat(60)}
                        tools={["buscar_produto"]}
                        locale="en-US"
                    />
                </I18nProvider>
            </ThemeProvider>,
        );
        const row = screen.getByTestId("conversation-streaming");
        const bubble = row.props.children;
        expect(flattenedStyle(bubble.props.style)).toMatchObject({
            maxWidth: "84%",
            minWidth: 0,
        });
        const inner = bubble.props.children[0];
        expect(flattenedStyle(inner.props.style)).toMatchObject({
            maxWidth: "100%",
            minWidth: 0,
        });
    });
    it("parses media fields from the raw attachment json and renders audio, sticker and cards", async () => {
        const parsed = parseMessageAttachments([
            {
                id: "att_raw",
                name: "voice.ogg",
                mime: "audio/ogg",
                size_bytes: 1200,
                url: null,
                kind: "audio",
                media_state: "ready",
                voice: true,
                forwarded: true,
                duration_ms: 42000,
                transcription_status: "ok",
                transcription_text: "Hi, how are you?",
            },
        ]);
        expect(parsed[0]).toMatchObject({
            id: "att_raw",
            kind: "audio",
            mediaState: "ready",
            voice: true,
            forwarded: true,
            durationMs: 42000,
            transcriptionStatus: "ok",
            transcriptionText: "Hi, how are you?",
        });

        await renderMessage(
            message({
                id: "msg_media",
                text: null,
                attachments: [
                    {
                        id: "att_audio",
                        name: "voice.ogg",
                        mime: "audio/ogg",
                        size_bytes: 1200,
                        url: null,
                        kind: "audio",
                        media_state: "ready",
                        voice: true,
                        duration_ms: 42000,
                        transcription_status: "ok",
                        transcription_text: "Hi, how are you?",
                    },
                    {
                        id: "att_sticker",
                        name: "sticker.webp",
                        mime: "image/webp",
                        size_bytes: 800,
                        url: null,
                        kind: "sticker",
                        media_state: "ready",
                    },
                    {
                        id: "att_pending",
                        name: "doc.pdf",
                        mime: "application/pdf",
                        size_bytes: 900,
                        url: null,
                        kind: "document",
                        media_state: "pending",
                    },
                    {
                        id: "att_danger",
                        name: "run.exe",
                        mime: "application/octet-stream",
                        size_bytes: 10,
                        url: null,
                        kind: "document",
                        media_state: "ready",
                        dangerous: true,
                    },
                ],
            }),
        );
        expect(screen.getByTestId("attachment-audio-att_audio")).toBeTruthy();
        expect(screen.getByTestId("audio-transcript-text-att_audio").props.children).toBe(
            "Hi, how are you?",
        );
        expect(screen.getByTestId("attachment-image-card-att_sticker")).toBeTruthy();
        expect(screen.getByTestId("attachment-pending-att_pending")).toBeTruthy();
        expect(screen.getByTestId("attachment-dangerous-att_danger")).toBeTruthy();
    });

    it("translates the legacy fixed media sentences in the bubble", async () => {
        setLocale("pt-BR");
        await renderMessage(
            message({
                id: "msg_legacy",
                text: UNSUPPORTED_HISTORY_TEXTS.audio,
            }),
            { locale: "pt-BR" },
        );
        expect(
            screen.getByText(catalogText("pt-BR", "conversation.media.unsupported.audio")),
        ).toBeTruthy();
    });
});
