jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-document-picker", () => ({
    getDocumentAsync: jest.fn(),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { useState } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import * as DocumentPicker from "expo-document-picker";
import { ConversationFileError } from "@console/api/conversationFiles";
import { DEFAULT_UI_CONFIG } from "@console/ui/config";
import { UiConfigProvider } from "../../../core/uiConfig";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { installKeyboardMock } from "../../../ui/testMocks";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import type {
    AttachmentUploadHandler,
    PickedAttachment,
} from "../../messaging/AttachmentTray";
import { ConversationComposer, type ConversationComposerProps } from "./ConversationComposer";

const getDocumentAsync = DocumentPicker.getDocumentAsync as jest.Mock;
let mockMaxFileBytes = 104_857_600;

async function uiConfigFetcher(): Promise<Response> {
    return {
        ok: true,
        json: async () => ({ max_file_bytes: mockMaxFileBytes }),
    } as Response;
}

function picked(overrides: Partial<PickedAttachment> = {}): PickedAttachment {
    return {
        name: "exam.pdf",
        size: 1024,
        mime: "application/pdf",
        uri: "content://documents/exam.pdf",
        ...overrides,
    };
}

type StatefulProps = Omit<Partial<ConversationComposerProps>, "draft" | "onDraftChange" | "onSend"> & {
    initialDraft?: string;
    onSend?: (text: string) => void;
    onUploadFile?: AttachmentUploadHandler;
    maxFileBytes?: number;
};

function StatefulComposer({
    initialDraft = "",
    onSend = jest.fn(),
    maxFileBytes,
    ...overrides
}: StatefulProps) {
    const [draft, setDraft] = useState(initialDraft);
    const config = {
        ...DEFAULT_UI_CONFIG,
        max_file_bytes: maxFileBytes ?? mockMaxFileBytes,
    };
    return (
        <UiConfigProvider initialConfig={config} fetcher={uiConfigFetcher as unknown as typeof fetch}>
            <ThemeProvider>
                <I18nProvider>
                    <ConversationComposer
                        draft={draft}
                        onDraftChange={setDraft}
                        canReply
                        closed={false}
                        reopenOnSend={false}
                        aiActive={false}
                        actorName="B Operator"
                        sending={false}
                        error={null}
                        conflict={false}
                        onReload={jest.fn()}
                        channel="whatsapp"
                        onSend={onSend}
                        reopened={false}
                        orgId="org_1"
                        conversationId="conv_1"
                        {...overrides}
                    />
                </I18nProvider>
            </ThemeProvider>
        </UiConfigProvider>
    );
}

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
    mockMaxFileBytes = 104_857_600;
    getDocumentAsync.mockReset();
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

    it("adds the clip without raising the resting bar and disables it outside WhatsApp", async () => {
        const view = await render(<StatefulComposer />);
        const attach = screen.getByTestId("conversation-composer-attach");
        expect(attach.props.accessibilityLabel).toBe("Attach file");
        expect(attach.props.accessibilityState).toEqual({ disabled: false, busy: false });
        expect(flattenedStyle(attach.props.style).width).toBe(44);
        expect(flattenedStyle(attach.props.style).height).toBe(44);
        expect(flattenedStyle(screen.getByTestId("conversation-composer").props.style).minHeight).toBe(
            56,
        );
        await view.unmount();

        await render(<StatefulComposer channel="site" />);
        const blocked = screen.getByTestId("conversation-composer-attach");
        expect(blocked.props.accessibilityLabel).toBe("Attachments cannot be sent yet");
        expect(blocked.props.accessibilityState).toEqual({ disabled: true, busy: false });
        await fireEvent.press(blocked);
        expect(getDocumentAsync).not.toHaveBeenCalled();
    });

    it("opens the system picker and keeps the composer unchanged when cancelled", async () => {
        getDocumentAsync.mockResolvedValue({ canceled: true, assets: null });
        await render(<StatefulComposer initialDraft="Keep this draft" />);
        const attach = screen.getByTestId("conversation-composer-attach");
        await fireEvent.press(attach);
        await waitFor(() => expect(getDocumentAsync).toHaveBeenCalledTimes(1));
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Keep this draft",
        );
        expect(screen.queryByTestId("conversation-composer-tray")).toBeNull();
        expect(screen.queryByText("File type not accepted.")).toBeNull();
    });

    it("queues a picked file and enables send without text", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "exam.pdf",
                    size: 2048,
                    mimeType: "application/pdf",
                    uri: "content://documents/exam.pdf",
                    lastModified: 1,
                },
            ],
        });
        const onUploadFile = jest.fn(async () => undefined);
        await render(<StatefulComposer onUploadFile={onUploadFile} />);
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("exam.pdf")).toBeTruthy());
        expect(screen.getByTestId("conversation-composer-tray")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-send").props.accessibilityState).toEqual({
            disabled: false,
            busy: false,
        });
        const item = screen.getByTestId(/^conversation-composer-tray-item-/);
        expect(flattenedStyle(item.props.style).backgroundColor).toBe(darkTokens.popSurfaceCard);
        expect(positiveBorderWidths(item.props.style)).toEqual([]);
    });

    it("rejects files by type and by size above the 100 MiB limit in the current language", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "run.sh",
                    size: 10,
                    mimeType: "text/x-shellscript",
                    uri: "content://documents/run.sh",
                    lastModified: 1,
                },
                {
                    name: "huge.pdf",
                    size: 104_857_601,
                    mimeType: "application/pdf",
                    uri: "content://documents/huge.pdf",
                    lastModified: 1,
                },
            ],
        });
        const view = await render(<StatefulComposer />);
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("huge.pdf")).toBeTruthy());
        expect(screen.getByText("File type not accepted.")).toBeTruthy();
        expect(screen.getByText("The file is over the 100 MB limit.")).toBeTruthy();
        expect(screen.queryByTestId(/^conversation-composer-tray-retry-/)).toBeNull();
        expect(screen.getByTestId("conversation-composer-send").props.accessibilityState).toEqual({
            disabled: true,
            busy: false,
        });
        await view.unmount();

        setLocale("pt-BR");
        await render(<StatefulComposer />);
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("huge.pdf")).toBeTruthy());
        expect(
            screen.getByText(translate("conversation.files.tooLarge", { limit: "100 MB" })),
        ).toBeTruthy();
        expect(screen.getByText(translate("conversation.files.typeNotAccepted"))).toBeTruthy();
    });

    it("uses the file limit from the server configuration", async () => {
        mockMaxFileBytes = 20_971_520;
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "server-limit.pdf",
                    size: 20_971_521,
                    mimeType: "application/pdf",
                    uri: "content://documents/server-limit.pdf",
                    lastModified: 1,
                },
            ],
        });
        await render(<StatefulComposer maxFileBytes={20_971_520} />);
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("server-limit.pdf")).toBeTruthy());
        expect(screen.getByText("The file is over the 20 MB limit.")).toBeTruthy();
        expect(screen.getByText("Up to 10 files · 20 MB per file")).toBeTruthy();
    });

    it("sends text with the first attachment and retries with the same identifier after a network drop", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "exam.pdf",
                    size: 2048,
                    mimeType: "application/pdf",
                    uri: "content://documents/exam.pdf",
                    lastModified: 1,
                },
            ],
        });
        const calls: Array<{
            clientMessageId: string;
            caption: string;
            name: string;
        }> = [];
        let attempts = 0;
        const onUploadFile: AttachmentUploadHandler = async (request) => {
            calls.push({
                clientMessageId: request.clientMessageId,
                caption: request.caption,
                name: request.file.name,
            });
            attempts += 1;
            if (attempts === 1) {
                throw new ConversationFileError(0, "network", "offline");
            }
        };
        const onSend = jest.fn();
        await render(
            <StatefulComposer
                initialDraft="  Here is the exam  "
                onSend={onSend}
                onUploadFile={onUploadFile}
            />,
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("exam.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(calls).toHaveLength(1));
        expect(calls[0]).toMatchObject({
            caption: "Here is the exam",
            name: "exam.pdf",
        });
        expect(calls[0]?.clientMessageId).toMatch(/^cmsg_/);
        expect(onSend).not.toHaveBeenCalled();
        await waitFor(() =>
            expect(screen.getByText("Could not send exam.pdf.")).toBeTruthy(),
        );
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "  Here is the exam  ",
        );
        const retry = screen.getByTestId(/^conversation-composer-tray-retry-/);
        await fireEvent.press(retry);
        await waitFor(() => expect(calls).toHaveLength(2));
        expect(calls[1]?.clientMessageId).toBe(calls[0]?.clientMessageId);
        expect(calls[1]?.caption).toBe("Here is the exam");
        expect(onSend).not.toHaveBeenCalled();
        await waitFor(() => expect(screen.queryByText("exam.pdf")).toBeNull());
        expect(screen.queryByTestId("conversation-composer-tray")).toBeNull();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
    });

    it("uploads several attachments in order with the caption on the first one", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "first.pdf",
                    size: 10,
                    mimeType: "application/pdf",
                    uri: "content://documents/first.pdf",
                    lastModified: 1,
                },
                {
                    name: "second.png",
                    size: 20,
                    mimeType: "image/png",
                    uri: "content://documents/second.png",
                    lastModified: 1,
                },
            ],
        });
        const calls: Array<{ name: string; caption: string }> = [];
        const onUploadFile: AttachmentUploadHandler = async (request) => {
            calls.push({ name: request.file.name, caption: request.caption });
        };
        await render(
            <StatefulComposer initialDraft="Both files" onUploadFile={onUploadFile} />,
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("second.png")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(calls).toHaveLength(2));
        expect(calls).toEqual([
            { name: "first.pdf", caption: "Both files" },
            { name: "second.png", caption: "" },
        ]);
        await waitFor(() => expect(screen.queryByText("first.pdf")).toBeNull());
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
    });

    it("cancels an in-flight attachment upload from the tray and keeps the draft", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "slow.pdf",
                    size: 10,
                    mimeType: "application/pdf",
                    uri: "content://documents/slow.pdf",
                    lastModified: 1,
                },
            ],
        });
        let capturedSignal: AbortSignal | null = null;
        const onUploadFile: AttachmentUploadHandler = (request) => {
            capturedSignal = request.signal;
            return new Promise((_resolve, reject) => {
                request.signal.addEventListener("abort", () => {
                    reject(new ConversationFileError(0, "aborted", "upload aborted"));
                });
            });
        };
        await render(
            <StatefulComposer initialDraft="Still here" onUploadFile={onUploadFile} />,
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("slow.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(screen.getByTestId(/^conversation-composer-tray-percent-/)).toBeTruthy());
        const cancel = screen.getByTestId(/^conversation-composer-tray-remove-/);
        expect(cancel.props.accessibilityLabel).toBe("Cancel upload of slow.pdf");
        await fireEvent.press(cancel);
        await waitFor(() => expect(screen.queryByText("slow.pdf")).toBeNull());
        expect((capturedSignal as AbortSignal | null)?.aborted).toBe(true);
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("Still here");
    });

    it("keeps the draft and attachments while the keyboard is open", async () => {
        const keyboard = installKeyboardMock();
        try {
            getDocumentAsync.mockResolvedValue({
                canceled: false,
                assets: [
                    {
                        name: "keyboard.pdf",
                        size: 10,
                        mimeType: "application/pdf",
                        uri: "content://documents/keyboard.pdf",
                        lastModified: 1,
                    },
                ],
            });
            await render(<StatefulComposer />);
            const input = screen.getByTestId("conversation-composer-input");
            await fireEvent.changeText(input, "Typing with the keyboard open");
            await fireEvent(input, "focus");
            await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
            await waitFor(() => expect(screen.getByText("keyboard.pdf")).toBeTruthy());
            await act(async () => {
                keyboard.emit("keyboardWillShow", 300);
                keyboard.emit("keyboardDidShow", 300);
            });
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Typing with the keyboard open",
            );
            expect(screen.getByText("keyboard.pdf")).toBeTruthy();
            expect(
                flattenedStyle(screen.getByTestId("conversation-composer").props.style).minHeight,
            ).toBe(56);
        } finally {
            keyboard.restore();
        }
    });
});

describe("ConversationComposer reply banner", () => {
    const reply = {
        message_id: "msg_1",
        author: { kind: "contact", id: null, name: "Ana Paula", participant_number: null },
        kind: "text",
        text: "Tem em azul?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
    };

    it("places the banner above the buttons and the field and focuses the field", async () => {
        await render(
            <StatefulComposer
                initialDraft="Answer"
                replyTarget={reply}
                onCancelReply={jest.fn()}
            />,
        );
        const tree = JSON.stringify(screen.toJSON());
        const bannerIndex = tree.indexOf("conversation-composer-reply-banner");
        const barIndex = tree.indexOf("conversation-composer-field");
        const buttonsIndex = tree.indexOf("conversation-composer-attach");
        expect(bannerIndex).toBeGreaterThanOrEqual(0);
        expect(bannerIndex).toBeLessThan(buttonsIndex);
        expect(bannerIndex).toBeLessThan(barIndex);
        const banner = screen.getByTestId("conversation-composer-reply-banner");
        expect(flattenedStyle(banner.props.style)).toMatchObject({
            backgroundColor: darkTokens.popSurfaceCard,
            borderRadius: 14,
        });
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("Answer");
    });

    it("cancels only the quote and keeps the typed text", async () => {
        const onCancelReply = jest.fn();
        await render(
            <StatefulComposer
                initialDraft="Keep typing"
                replyTarget={reply}
                onCancelReply={onCancelReply}
            />,
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-reply-banner-cancel"));
        expect(onCancelReply).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Keep typing",
        );
    });

    it("hides the banner in the read-only composer", async () => {
        await render(
            <StatefulComposer
                replyTarget={reply}
                onCancelReply={jest.fn()}
                canReply={false}
            />,
        );
        expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull();
        expect(screen.getByTestId("conversation-composer-readonly")).toBeTruthy();
    });
});
