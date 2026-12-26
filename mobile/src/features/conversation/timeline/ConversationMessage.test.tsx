jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import type { ConversationMessage } from "@console/api/conversation";
import { setToken } from "@console/api/client";
import {
    replyFixturesC,
    replyFixturesR,
    type ReplyRFixture,
} from "@console/replies/fixtures";
import { replySummary } from "@console/replies/replySummary";
import type { MessageReply } from "@console/replies/types";
import { LONG_PRESS_MS } from "../reply/SwipeToReply";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { STICKER_MAX_SIZE } from "../attachments/AttachmentList";
import { clearImageSizeCache, IMAGE_GAP, IMAGE_MARGIN } from "../attachments/imageLayout";
import { parseMessageAttachments } from "../attachments";
import { UNSUPPORTED_HISTORY_TEXTS, catalogText } from "@console/media/mediaText";
import {
    ConversationMessageItem,
    StreamingMessageRow,
    type ReplyConversationMessage,
} from "./ConversationMessage";

function message(overrides: Partial<ReplyConversationMessage> = {}): ReplyConversationMessage {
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
    value: ReplyConversationMessage,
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

    it("aligns the photo caption at 12 px with and without a quote", async () => {
        const image = {
            id: "att_caption",
            name: "photo.png",
            mime: "image/png",
            size_bytes: 2048,
            url: null,
        };
        for (const withQuote of [false, true]) {
            const response = message({
                id: withQuote ? "msg_caption_quote" : "msg_caption_plain",
                text: "Caption text",
                attachments: [image],
                ...(withQuote
                    ? {
                          reply: {
                              message_id: "msg_origin",
                              state: "linked" as const,
                              author: { kind: "contact", id: null, name: "Ana", participant_number: null },
                              kind: "text" as const,
                              text: "Original",
                              duration_ms: null,
                              file_name: null,
                              protected: false,
                              thumbnail: null,
                              delivery: null,
                          },
                      }
                    : {}),
            });
            const view = await renderMessage(response);
            await fireEvent(screen.getByTestId(`attachment-image-${image.id}`), "load", {
                nativeEvent: { source: { width: 400, height: 300 } },
            });
            const caption = screen.getByTestId(`attachment-caption-${image.id}`);
            expect(flattenedStyle(caption.props.style)).toMatchObject({
                width: 240,
                paddingHorizontal: 8,
            });
            const card = screen.getByTestId(`attachment-image-card-${image.id}`);
            expect(flattenedStyle(card.parent?.props.style)).toMatchObject({ padding: 4 });
            await view.unmount();
        }
    });

    it("grows the reply photo with the bubble when the header is wider than 240 px", async () => {
        const reply = {
            message_id: "msg_origin",
            state: "linked" as const,
            author: { kind: "contact" as const, id: null, name: "Ana Paula", participant_number: null },
            kind: "text" as const,
            text: "Original",
            duration_ms: null,
            file_name: null,
            protected: false,
            thumbnail: null,
            delivery: null,
        };
        const value = message({
            id: "msg_photo_wide",
            text: "Caption",
            reply,
            can_reply: true,
            attachments: [
                {
                    id: "att_wide",
                    name: "photo.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                    kind: "image",
                },
            ],
        });
        await renderMessage(value, { clientName: "A very long client name that widens the header" });
        const bubble = screen.getByTestId("conversation-message-bubble-msg_photo_wide");
        await fireEvent(bubble, "layout", {
            nativeEvent: { layout: { width: 300, height: 200 } },
        });
        await fireEvent(screen.getByTestId("attachment-image-att_wide"), "load", {
            nativeEvent: { source: { width: 400, height: 300 } },
        });
        const quote = screen.getByTestId("conversation-message-quote-msg_photo_wide");
        expect(flattenedStyle(quote.props.style)).toMatchObject({
            marginLeft: IMAGE_MARGIN,
            marginRight: IMAGE_MARGIN,
            marginBottom: 2,
        });
        const card = screen.getByTestId("attachment-image-card-att_wide");
        expect(flattenedStyle(card.props.style).width).toBe(292);
        const button = screen.getByTestId("attachment-image-button-att_wide");
        expect(flattenedStyle(button.props.style)).toMatchObject({ width: 292, height: 219 });
        const image = screen.getByTestId("attachment-image-att_wide");
        expect(image.props.resizeMode).toBe("contain");
        expect(flattenedStyle(image.props.style)).toMatchObject({ width: 292, height: 219 });
        const caption = screen.getByTestId("attachment-caption-att_wide");
        expect(flattenedStyle(caption.props.style)).toMatchObject({
            width: 292,
            paddingHorizontal: 8,
        });
    });

    it("keeps the reply block and the photo at the same width with 4 px margins", async () => {
        const reply = {
            message_id: "msg_origin",
            state: "linked" as const,
            author: { kind: "contact" as const, id: null, name: "Ana Paula", participant_number: null },
            kind: "text" as const,
            text: "Original",
            duration_ms: null,
            file_name: null,
            protected: false,
            thumbnail: null,
            delivery: null,
        };
        const value = message({
            id: "msg_photo_fit",
            text: null,
            reply,
            can_reply: true,
            attachments: [
                {
                    id: "att_fit",
                    name: "photo.png",
                    mime: "image/png",
                    size_bytes: 2048,
                    url: null,
                    kind: "image",
                },
            ],
        });
        await renderMessage(value);
        const bubble = screen.getByTestId("conversation-message-bubble-msg_photo_fit");
        await fireEvent(bubble, "layout", {
            nativeEvent: { layout: { width: 248, height: 200 } },
        });
        await fireEvent(screen.getByTestId("attachment-image-att_fit"), "load", {
            nativeEvent: { source: { width: 400, height: 300 } },
        });
        const quote = screen.getByTestId("conversation-message-quote-msg_photo_fit");
        expect(flattenedStyle(quote.props.style)).toMatchObject({
            marginLeft: IMAGE_MARGIN,
            marginRight: IMAGE_MARGIN,
            alignSelf: "stretch",
        });
        const card = screen.getByTestId("attachment-image-card-att_fit");
        expect(flattenedStyle(card.props.style).width).toBe(240);
        const stack = card.parent;
        expect(flattenedStyle(stack?.props.style)).toMatchObject({ padding: IMAGE_MARGIN });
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

function testIdOrder(): string[] {
    const ids: string[] = [];
    const walk = (node: unknown): void => {
        if (Array.isArray(node)) {
            node.forEach(walk);
            return;
        }
        if (node === null || typeof node !== "object") return;
        const record = node as { props?: { testID?: unknown }; children?: unknown };
        if (typeof record.props?.testID === "string") ids.push(record.props.testID);
        if (record.children !== undefined) walk(record.children);
    };
    walk(screen.toJSON());
    return ids;
}

function hasAncestor(node: { parent: unknown } | null, testID: string): boolean {
    let current = node as { parent: unknown; props?: { testID?: unknown } } | null;
    while (current !== null && current !== undefined) {
        if (current.props?.testID === testID) return true;
        current = current.parent as { parent: unknown; props?: { testID?: unknown } } | null;
    }
    return false;
}

let responseSequence = 0;

function responseForFixture(fixture: ReplyRFixture): {
    message: ReplyConversationMessage;
    attachmentId: string | null;
} {
    responseSequence += 1;
    const id = `msg_response_${responseSequence}`;
    const attachmentId = `att_response_${responseSequence}`;
    const base: Partial<ReplyConversationMessage> = {
        id,
        text: null,
        reply: fixture.reply,
        can_reply: true,
        ...(fixture.hasReactions
            ? {
                  reactions: [{ emoji: "👍", count: 1, reactors: [{ kind: "contact", name: "Ana" }] }],
                  reactions_revision: 1,
                  can_react: true,
              }
            : {}),
    };
    switch (fixture.responseKind) {
        case "text":
            return { message: message({ ...base, text: "Reply text" }), attachmentId: null };
        case "emoji":
            return { message: message({ ...base, text: "👍" }), attachmentId: null };
        case "image":
            return {
                message: message({
                    ...base,
                    text: fixture.title.includes("without caption") ? null : "Photo caption",
                    attachments: [
                        {
                            id: attachmentId,
                            name: "photo.png",
                            mime: "image/png",
                            size_bytes: 2048,
                            url: null,
                            kind: "image",
                        },
                    ],
                }),
                attachmentId,
            };
        case "video":
            return {
                message: message({
                    ...base,
                    text: "Video caption",
                    attachments: [
                        {
                            id: attachmentId,
                            name: "demo.mp4",
                            mime: "video/mp4",
                            size_bytes: 4096,
                            url: null,
                            kind: "video",
                        },
                    ],
                }),
                attachmentId,
            };
        case "voice":
            return {
                message: message({
                    ...base,
                    attachments: [
                        {
                            id: attachmentId,
                            name: "note.ogg",
                            mime: "audio/ogg",
                            size_bytes: 1200,
                            url: null,
                            kind: "audio",
                            voice: true,
                            duration_ms: 32000,
                            transcription_status: "ok",
                            transcription_text: "Spoken words",
                        },
                    ],
                }),
                attachmentId,
            };
        case "document":
            return {
                message: message({
                    ...base,
                    text: "Document caption",
                    attachments: [
                        {
                            id: attachmentId,
                            name: "order.pdf",
                            mime: "application/pdf",
                            size_bytes: 8192,
                            url: null,
                            kind: "document",
                        },
                    ],
                }),
                attachmentId,
            };
        case "sticker":
            return {
                message: message({
                    ...base,
                    attachments: [
                        {
                            id: attachmentId,
                            name: "sticker.webp",
                            mime: "image/webp",
                            size_bytes: 800,
                            url: null,
                            kind: "sticker",
                        },
                    ],
                }),
                attachmentId,
            };
        default:
            return { message: message(base), attachmentId: null };
    }
}

function contentTestId(fixture: ReplyRFixture, messageId: string, attachmentId: string | null): string {
    switch (fixture.responseKind) {
        case "text":
        case "emoji":
            return `conversation-message-text-${messageId}`;
        case "image":
        case "sticker":
            return `attachment-image-card-${attachmentId}`;
        case "video":
        case "document":
            return `attachment-file-${attachmentId}`;
        case "voice":
            return `attachment-audio-${attachmentId}`;
        default:
            return `conversation-message-text-${messageId}`;
    }
}

function expectedQuoteLabel(reply: MessageReply, fixture: ReplyRFixture): string {
    const summary = replySummary(reply, "pt-BR", fixture.context ?? {});
    if (summary.name === null || summary.name === "") {
        return translate("conversation.reply.quoteLabelNoName", {
            summary: summary.text,
        });
    }
    return translate("conversation.reply.quoteLabel", {
        name: summary.name,
        summary: summary.text,
    });
}

describe("ConversationMessageItem reply compositions R1 to R8", () => {
    for (const fixture of replyFixturesR) {
        it(`${fixture.rule} ${fixture.title}`, async () => {
            setLocale("pt-BR");
            const onQuotePress = jest.fn();
            const { message: response, attachmentId } = responseForFixture(fixture);
            await renderMessage(response, {
                locale: "pt-BR",
                currentMemberId: fixture.context?.currentMemberId ?? null,
                isOwnerPersonalLine: fixture.context?.isOwnerPersonalLine ?? false,
                onQuotePress,
            });
            const bubbleId = `conversation-message-bubble-${response.id}`;
            const quoteId = `conversation-message-quote-${response.id}`;
            const headerId = `conversation-message-header-${response.id}`;
            const bubble = screen.getByTestId(bubbleId);
            const quote = screen.getByTestId(quoteId);
            expect(quote.props.accessibilityRole).toBe("button");
            expect(quote.props.accessibilityLabel).toBe(expectedQuoteLabel(fixture.reply, fixture));
            expect(hasAncestor(quote, bubbleId)).toBe(true);
            const contentId = contentTestId(fixture, response.id, attachmentId);
            expect(screen.getByTestId(contentId)).toBeTruthy();
            const order = testIdOrder();
            expect(order.indexOf(headerId)).toBeGreaterThanOrEqual(0);
            expect(order.indexOf(headerId)).toBeLessThan(order.indexOf(quoteId));
            expect(order.indexOf(quoteId)).toBeLessThan(order.indexOf(contentId));
            expect(order.indexOf(`conversation-message-author-${response.id}`)).toBeLessThan(
                order.indexOf(quoteId),
            );
            if (fixture.responseKind === "image" && attachmentId !== null) {
                const imageCard = screen.getByTestId(`attachment-image-card-${attachmentId}`);
                expect(flattenedStyle(quote.props.style)).toMatchObject({
                    marginLeft: IMAGE_MARGIN,
                    marginRight: IMAGE_MARGIN,
                    marginBottom: 2,
                    minWidth: 176,
                });
                expect(flattenedStyle(imageCard.parent?.props.style)).toMatchObject({
                    padding: IMAGE_MARGIN,
                });
                if (fixture.title.includes("without caption")) {
                    expect(screen.queryByTestId(`conversation-message-text-${response.id}`)).toBeNull();
                } else {
                    const captionId = `attachment-caption-${attachmentId}`;
                    expect(order.indexOf(contentId)).toBeLessThan(order.indexOf(captionId));
                }
            }
            if ((fixture.responseKind === "video" || fixture.responseKind === "document") && attachmentId !== null) {
                const captionId = `conversation-message-text-${response.id}`;
                expect(order.indexOf(contentId)).toBeLessThan(order.indexOf(captionId));
            }
            if (fixture.responseKind === "voice" && attachmentId !== null) {
                expect(screen.getByTestId(`attachment-audio-${attachmentId}`)).toBeTruthy();
                expect(screen.getByTestId(`audio-transcript-text-${attachmentId}`).props.children).toBe(
                    "Spoken words",
                );
                expect(screen.queryByText("Spoken words", { exact: true })).not.toBeNull();
                const quoteTree = JSON.stringify(
                    screen.getByTestId(quoteId).props.accessibilityLabel,
                );
                expect(quoteTree).not.toContain("Spoken words");
            }
            if (fixture.responseKind === "sticker" && attachmentId !== null) {
                const stickerCard = screen.getByTestId(`attachment-image-card-${attachmentId}`);
                expect(176).toBeGreaterThan(STICKER_MAX_SIZE);
                expect(flattenedStyle(quote.props.style).minWidth).toBe(176);
                expect(flattenedStyle(stickerCard.props.style)).toMatchObject({
                    width: STICKER_MAX_SIZE,
                });
                expect(
                    flattenedStyle(
                        screen.getByTestId(`attachment-image-button-${attachmentId}`).props.style,
                    ),
                ).toMatchObject({
                    width: STICKER_MAX_SIZE,
                    height: STICKER_MAX_SIZE,
                });
                expect(flattenedStyle(quote.props.style)).toMatchObject({
                    marginLeft: IMAGE_MARGIN,
                    marginRight: IMAGE_MARGIN,
                });
                expect(order.indexOf(quoteId)).toBeLessThan(order.indexOf(contentId));
            }
            if (fixture.responseKind === "emoji") {
                expect(screen.getByTestId(`conversation-message-text-${response.id}`)).toBeTruthy();
                expect(screen.getByText("👍")).toBeTruthy();
            }
            if (fixture.hasReactions) {
                const pillId = `reaction-pill-${response.id}`;
                expect(screen.getByTestId(pillId)).toBeTruthy();
                expect(hasAncestor(screen.getByTestId(pillId), bubbleId)).toBe(false);
                expect(order.indexOf(quoteId)).toBeLessThan(order.indexOf(pillId));
            }
            fireEvent.press(quote);
            expect(onQuotePress).toHaveBeenCalledWith(fixture.reply);
        });
    }

    it("renders the unavailable quote inside the bubble without a name", async () => {
        setLocale("pt-BR");
        const fixture = replyFixturesC.find((entry) => entry.rule === "C13");
        expect(fixture).toBeDefined();
        const replyMessage = message({
            id: "msg_unavailable",
            text: "Still here",
            reply: fixture!.reply,
            can_reply: true,
        });
        await renderMessage(replyMessage, { locale: "pt-BR" });
        const bubbleId = "conversation-message-bubble-msg_unavailable";
        const quoteId = "conversation-message-quote-msg_unavailable";
        const quote = screen.getByTestId(quoteId);
        expect(hasAncestor(quote, bubbleId)).toBe(true);
        expect(quote.props.accessibilityLabel).toBe(
            translate("conversation.reply.quoteLabelNoName", {
                summary: fixture!.expect.text,
            }),
        );
        expect(screen.queryByTestId(`${quoteId}-name`)).toBeNull();
        expect(screen.getByTestId(`${quoteId}-line`).props.numberOfLines).toBe(3);
        const order = testIdOrder();
        expect(order.indexOf(`conversation-message-author-msg_unavailable`)).toBeLessThan(
            order.indexOf(quoteId),
        );
        expect(order.indexOf(quoteId)).toBeLessThan(
            order.indexOf("conversation-message-text-msg_unavailable"),
        );
    });

    it("shows the not-delivered note for a quote skipped on WhatsApp", async () => {
        setLocale("pt-BR");
        const fixture = replyFixturesR[0];
        const skippedReply = { ...fixture.reply, delivery: "skipped" as const };
        const response = message({
            id: "msg_skipped",
            text: "Sent without quote",
            reply: skippedReply,
            can_reply: true,
        });
        await renderMessage(response, { locale: "pt-BR" });
        const note = screen.getByTestId("conversation-message-quote-note-msg_skipped");
        expect(note.props.children).toBeDefined();
        const noteText = catalogText("pt-BR", "conversation.reply.notDelivered");
        expect(screen.getByText(noteText)).toBeTruthy();
        const order = testIdOrder();
        expect(order.indexOf("conversation-message-text-msg_skipped")).toBeLessThan(
            order.indexOf("conversation-message-quote-note-msg_skipped"),
        );
        expect(flattenedStyle(screen.getByText(noteText).props.style)).toMatchObject({
            color: darkTokens.popWarnText,
            fontSize: 11,
            lineHeight: 15,
        });
    });

    it("omits the not-delivered note for sent and pending deliveries", async () => {
        setLocale("pt-BR");
        for (const delivery of ["sent", "pending", null] as const) {
            const fixture = replyFixturesR[0];
            const view = await renderMessage(
                message({
                    id: `msg_delivery_${String(delivery)}`,
                    text: "Delivered",
                    reply: { ...fixture.reply, delivery },
                    can_reply: true,
                }),
                { locale: "pt-BR" },
            );
            expect(screen.queryByTestId(`conversation-message-quote-note-msg_delivery_${String(delivery)}`)).toBeNull();
            await view.unmount();
        }
    });
});

function swipeEvent(pageX: number, pageY: number) {
    const point = {
        pageX,
        pageY,
        identifier: 1,
        target: 1,
        timestamp: 1,
        locationX: pageX,
        locationY: pageY,
    };
    return {
        nativeEvent: { pageX, pageY, touches: [point], changedTouches: [point] },
    } as never;
}

describe("ConversationMessageItem reply gestures and accessibility", () => {
    it("exposes the Reply accessibility action on the bubble and calls onReply", async () => {
        const onReply = jest.fn();
        const value = message({ id: "msg_a11y", text: "Reply to me", can_reply: true });
        await renderMessage(value, { onReply });
        const bubble = screen.getByTestId("conversation-message-bubble-msg_a11y");
        expect(bubble.props.accessibilityActions).toEqual([
            { name: "reply", label: "Reply" },
        ]);
        await act(async () => {
            bubble.props.onAccessibilityAction({ nativeEvent: { actionName: "reply" } });
        });
        expect(onReply).toHaveBeenCalledWith(value);
        const order = testIdOrder();
        expect(order.indexOf("conversation-message-author-msg_a11y")).toBeLessThan(
            order.indexOf("conversation-message-text-msg_a11y"),
        );
    });

    it("hides every reply action when the server omits can_reply", async () => {
        const onReply = jest.fn();
        const onOpenSheet = jest.fn();
        const value = message({ id: "msg_old", text: "Legacy server", can_reply: undefined });
        await renderMessage(value, { onReply, onOpenSheet });
        const bubble = screen.getByTestId("conversation-message-bubble-msg_old");
        expect(bubble.props.accessibilityActions).toBeUndefined();
        expect(bubble.props.onAccessibilityAction).toBeUndefined();
        const swipe = screen.getByTestId("conversation-message-swipe-msg_old");
        await act(async () => {
            swipe.props.onStartShouldSetResponderCapture(swipeEvent(100, 300));
            expect(swipe.props.onMoveShouldSetResponder(swipeEvent(200, 300))).toBe(false);
        });
        expect(onReply).not.toHaveBeenCalled();
        expect(onOpenSheet).not.toHaveBeenCalled();
    });

    it("has no gesture handlers at all when nothing can be done with the message", async () => {
        const value = message({ id: "msg_none", text: null, attachments: null });
        await renderMessage(value, { onOpenSheet: jest.fn() });
        const swipe = screen.getByTestId("conversation-message-swipe-msg_none");
        expect(swipe.props.onStartShouldSetResponderCapture).toBeUndefined();
        expect(swipe.props.onMoveShouldSetResponder).toBeUndefined();
    });

    it("replies after dragging past 56 px on a replyable message", async () => {
        const onReply = jest.fn();
        const value = message({ id: "msg_drag", text: "Drag me", can_reply: true });
        await renderMessage(value, { onReply });
        const swipe = screen.getByTestId("conversation-message-swipe-msg_drag");
        await act(async () => {
            swipe.props.onStartShouldSetResponderCapture(swipeEvent(100, 300));
            expect(swipe.props.onMoveShouldSetResponder(swipeEvent(113, 300))).toBe(true);
            swipe.props.onResponderGrant();
            swipe.props.onResponderMove(swipeEvent(168, 300));
            swipe.props.onResponderRelease();
        });
        expect(onReply).toHaveBeenCalledWith(value);
    });

    it("opens the sheet after a 450 ms long press", async () => {
        jest.useFakeTimers();
        try {
            const onOpenSheet = jest.fn();
            const value = message({ id: "msg_long", text: "Hold me", can_reply: true });
            await renderMessage(value, { onOpenSheet });
            const swipe = screen.getByTestId("conversation-message-swipe-msg_long");
            await act(async () => {
                swipe.props.onStartShouldSetResponderCapture(swipeEvent(100, 300));
                jest.advanceTimersByTime(LONG_PRESS_MS);
            });
            expect(onOpenSheet).toHaveBeenCalledWith(value);
        } finally {
            jest.useRealTimers();
        }
    });

    it("does not start a swipe that touches the audio player bar", async () => {
        const onReply = jest.fn();
        const value = message({
            id: "msg_audio_drag",
            text: null,
            can_reply: true,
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
                    transcription_status: "none",
                },
            ],
        });
        await renderMessage(value, { onReply });
        const audio = screen.getByTestId("attachment-audio-section-att_audio");
        const swipe = screen.getByTestId("conversation-message-swipe-msg_audio_drag");
        await act(async () => {
            swipe.props.onStartShouldSetResponderCapture(swipeEvent(100, 300));
            audio.props.onTouchStart();
            expect(swipe.props.onMoveShouldSetResponder(swipeEvent(200, 300))).toBe(false);
            audio.props.onTouchEnd();
        });
        expect(onReply).not.toHaveBeenCalled();
    });
});
