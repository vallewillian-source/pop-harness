jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-document-picker", () => ({
    getDocumentAsync: jest.fn(),
}));

import "../../ui/testMocks";
import type { ReactNode } from "react";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react-native";
import * as DocumentPicker from "expo-document-picker";
import { ConversationFileError } from "@console/api/conversationFiles";
import { I18nProvider, setLocale, translate } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { positiveBorderWidths } from "../../ui/testStyles";
import {
    AttachmentTray,
    attachmentReasonText,
    pickAttachments,
    useAttachmentQueue,
    type AttachmentQueueItem,
    type AttachmentUploadHandler,
    type PickedAttachment,
    type UseAttachmentQueueOptions,
} from "./AttachmentTray";

const getDocumentAsync = DocumentPicker.getDocumentAsync as jest.Mock;

function picked(overrides: Partial<PickedAttachment> = {}): PickedAttachment {
    return {
        name: "exam.pdf",
        size: 1024,
        mime: "application/pdf",
        uri: "content://documents/exam.pdf",
        ...overrides,
    };
}

function wrapper({ children }: { children: ReactNode }) {
    return (
        <ThemeProvider>
            <I18nProvider>{children}</I18nProvider>
        </ThemeProvider>
    );
}

const baseQueueOptions: UseAttachmentQueueOptions = {
    enabled: true,
    maxFileBytes: 104_857_600,
    resetKey: "org_1:conv_1",
    text: "",
    onUpload: jest.fn(async () => undefined),
};

beforeEach(() => {
    setLocale("en-US");
    getDocumentAsync.mockReset();
});

afterEach(() => {
    setLocale("en-US");
});

describe("pickAttachments", () => {
    it("opens the system picker for the accepted types and maps the selection", async () => {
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
                {
                    name: "photo.png",
                    mimeType: "image/png",
                    uri: "content://documents/photo.png",
                    lastModified: 1,
                    file: { size: 11, type: "image/png" },
                },
            ],
        });
        const files = await pickAttachments();
        expect(getDocumentAsync).toHaveBeenCalledWith(
            expect.objectContaining({
                multiple: true,
                copyToCacheDirectory: false,
                base64: false,
            }),
        );
        expect(files).toEqual([
            {
                name: "exam.pdf",
                size: 2048,
                mime: "application/pdf",
                uri: "content://documents/exam.pdf",
                file: undefined,
            },
            {
                name: "photo.png",
                size: 11,
                mime: "image/png",
                uri: "content://documents/photo.png",
                file: { size: 11, type: "image/png" },
            },
        ]);
    });

    it("returns an empty list when the picker is cancelled", async () => {
        getDocumentAsync.mockResolvedValue({ canceled: true, assets: null });
        await expect(pickAttachments()).resolves.toEqual([]);
    });
});

describe("useAttachmentQueue", () => {
    it("leaves the queue untouched when the picker is cancelled", async () => {
        const onUpload = jest.fn(async () => undefined);
        const { result } = await renderHook(() => useAttachmentQueue(baseQueueOptions), {
            wrapper,
        });
        await act(async () => {
            result.current.addFiles([picked()]);
        });
        const before = result.current.items;
        expect(before).toHaveLength(1);
        getDocumentAsync.mockResolvedValue({ canceled: true, assets: null });
        await act(async () => {
            await result.current.pick();
        });
        expect(result.current.items).toEqual(before);
        expect(result.current.notice).toBeNull();
        expect(result.current.uploading).toBe(false);
        expect(onUpload).not.toHaveBeenCalled();
    });

    it("rejects executables, scripts and files above the 100 MiB limit", async () => {
        const onUpload = jest.fn(async () => undefined);
        const { result } = await renderHook(
            () => useAttachmentQueue({ ...baseQueueOptions, onUpload }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([
                picked({ name: "run.sh", mime: "text/x-shellscript" }),
                picked({ name: "setup.exe", mime: "application/octet-stream" }),
                picked({ name: "huge.pdf", size: 104_857_601 }),
                picked({ name: "exact.pdf", size: 104_857_600 }),
            ]);
        });
        expect(result.current.items).toHaveLength(4);
        expect(result.current.items[0]).toMatchObject({
            status: "rejected",
            reason: { kind: "type_not_accepted" },
        });
        expect(result.current.items[1]).toMatchObject({
            status: "rejected",
            reason: { kind: "type_not_accepted" },
        });
        expect(result.current.items[2]).toMatchObject({
            status: "rejected",
            reason: { kind: "too_large", limit: 104_857_600 },
        });
        expect(result.current.items[3]).toMatchObject({ status: "queued", reason: null });
        expect(result.current.hasRejected).toBe(true);
        expect(result.current.hasFiles).toBe(true);
        let sent = true;
        await act(async () => {
            sent = await result.current.send();
        });
        expect(sent).toBe(false);
        expect(onUpload).not.toHaveBeenCalled();
    });

    it("uses the server file limit resolved by the composer", async () => {
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    maxFileBytes: 20_971_520,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([
                picked({ name: "limit.bin", size: 20_971_521, mime: "application/pdf" }),
                picked({ name: "ok.pdf", size: 20_971_520 }),
            ]);
        });
        expect(result.current.items[0]).toMatchObject({
            status: "rejected",
            reason: { kind: "too_large", limit: 20_971_520 },
        });
        expect(result.current.items[1]).toMatchObject({ status: "queued" });
    });

    it("limits the tray to ten files per send", async () => {
        const { result } = await renderHook(() => useAttachmentQueue(baseQueueOptions), {
            wrapper,
        });
        await act(async () => {
            result.current.addFiles(
                Array.from({ length: 11 }, (_, index) =>
                    picked({ name: `file-${String(index)}.pdf` }),
                ),
            );
        });
        expect(result.current.items).toHaveLength(10);
        expect(result.current.notice).toEqual({ kind: "queue_full" });
    });

    it("retries a failed upload with the same client message id and caption", async () => {
        const requests: Array<{ clientMessageId: string; caption: string }> = [];
        let attempts = 0;
        const onUpload: AttachmentUploadHandler = async (request) => {
            requests.push({ clientMessageId: request.clientMessageId, caption: request.caption });
            attempts += 1;
            if (attempts === 1) {
                throw new ConversationFileError(0, "network", "offline");
            }
        };
        const onTextConsumed = jest.fn();
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    text: "Caption for the exam",
                    onUpload,
                    onTextConsumed,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([picked()]);
        });
        let sent = true;
        await act(async () => {
            sent = await result.current.send();
        });
        expect(sent).toBe(false);
        expect(result.current.items[0]).toMatchObject({
            status: "failed",
            reason: { kind: "upload_failed" },
        });
        expect(result.current.items[0]?.clientMessageId).toMatch(/^cmsg_/);
        expect(requests).toHaveLength(1);
        expect(requests[0]?.caption).toBe("Caption for the exam");
        expect(onTextConsumed).not.toHaveBeenCalled();
        const failedId = result.current.items[0]?.id ?? "";
        const clientMessageId = result.current.items[0]?.clientMessageId;

        await act(async () => {
            result.current.retry(failedId);
        });
        await waitFor(() => expect(result.current.items).toHaveLength(0));
        expect(result.current.uploading).toBe(false);
        expect(requests).toHaveLength(2);
        expect(requests[1]?.clientMessageId).toBe(clientMessageId);
        expect(requests[1]?.caption).toBe("Caption for the exam");
        expect(onTextConsumed).toHaveBeenCalledWith("Caption for the exam");
    });

    it("reports real progress and keeps the item until the upload finishes", async () => {
        let finish: (() => void) | null = null;
        let onProgress: ((percent: number) => void) | null = null;
        const onUpload: AttachmentUploadHandler = (request) => {
            onProgress = request.onProgress;
            return new Promise<void>((resolve) => {
                finish = resolve;
            });
        };
        const { result } = await renderHook(
            () => useAttachmentQueue({ ...baseQueueOptions, onUpload }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([picked()]);
        });
        let pending: Promise<boolean> = Promise.resolve(false);
        await act(async () => {
            pending = result.current.send();
        });
        await waitFor(() => expect(result.current.uploading).toBe(true));
        expect(result.current.items[0]).toMatchObject({
            status: "uploading",
            progress: 0,
        });
        await act(async () => {
            onProgress?.(37);
        });
        expect(result.current.items[0]?.progress).toBe(37);
        await act(async () => {
            onProgress?.(100);
        });
        expect(result.current.items[0]?.progress).toBe(100);
        await act(async () => {
            finish?.();
            await pending;
        });
        expect(result.current.items).toHaveLength(0);
        expect(result.current.uploading).toBe(false);
    });

    it("cancels an in-flight upload without clearing the caption", async () => {
        let capturedSignal: AbortSignal | null = null;
        const onUpload: AttachmentUploadHandler = (request) => {
            capturedSignal = request.signal;
            return new Promise((_resolve, reject) => {
                request.signal.addEventListener("abort", () => {
                    reject(new ConversationFileError(0, "aborted", "upload aborted"));
                });
            });
        };
        const onTextConsumed = jest.fn();
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    text: "Keep me",
                    onUpload,
                    onTextConsumed,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([picked()]);
        });
        let pending: Promise<boolean> = Promise.resolve(false);
        await act(async () => {
            pending = result.current.send();
        });
        await waitFor(() => expect(result.current.items[0]?.status).toBe("uploading"));
        const id = result.current.items[0]?.id ?? "";
        await act(async () => {
            result.current.remove(id);
        });
        let settled = true;
        await act(async () => {
            settled = await pending;
        });
        expect(settled).toBe(false);
        expect((capturedSignal as AbortSignal | null)?.aborted).toBe(true);
        expect(result.current.items).toHaveLength(0);
        expect(result.current.uploading).toBe(false);
        expect(onTextConsumed).not.toHaveBeenCalled();
    });

    it("sends text longer than the caption limit after the files", async () => {
        const onUpload = jest.fn(async () => undefined);
        const onSendText = jest.fn(async () => true);
        const onTextConsumed = jest.fn();
        const longText = "a".repeat(1025);
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    text: longText,
                    onUpload,
                    onSendText,
                    onTextConsumed,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([picked()]);
        });
        let sent = false;
        await act(async () => {
            sent = await result.current.send();
        });
        expect(sent).toBe(true);
        expect(onUpload).toHaveBeenCalledWith(
            expect.objectContaining({ caption: "", clientMessageId: expect.stringMatching(/^cmsg_/) }),
        );
        expect(onSendText).toHaveBeenCalledWith(longText);
        expect(onTextConsumed).toHaveBeenCalledWith(longText);
    });
});

describe("AttachmentTray", () => {
    function item(overrides: Partial<AttachmentQueueItem> = {}): AttachmentQueueItem {
        return {
            id: "local_1",
            file: picked(),
            name: "exam.pdf",
            size: 2_097_152,
            mime: "application/pdf",
            clientMessageId: "cmsg_1",
            status: "uploading",
            progress: 42,
            caption: "",
            replyToMessageId: null,
            reason: null,
            ...overrides,
        };
    }

    it("shows name, size, real progress, cancel and retry with localized errors", async () => {
        const onRemove = jest.fn();
        const onRetry = jest.fn();
        const items: AttachmentQueueItem[] = [
            item({ id: "uploading" }),
            item({
                id: "failed",
                name: "contract.docx",
                status: "failed",
                progress: 0,
                reason: { kind: "upload_failed" },
            }),
            item({
                id: "too-large",
                name: "video.mp4",
                status: "rejected",
                progress: 0,
                reason: { kind: "too_large", limit: 104_857_600 },
            }),
            item({
                id: "bad-type",
                name: "script.sh",
                status: "rejected",
                progress: 0,
                reason: { kind: "type_not_accepted" },
            }),
        ];
        await render(
            <ThemeProvider>
                <I18nProvider>
                    <AttachmentTray
                        items={items}
                        maxFileBytes={104_857_600}
                        notice={null}
                        onRemove={onRemove}
                        onRetry={onRetry}
                    />
                </I18nProvider>
            </ThemeProvider>,
        );
        expect(screen.getByTestId("attachment-tray-name-uploading").props.children).toBe(
            "exam.pdf",
        );
        expect(screen.getByTestId("attachment-tray-size-uploading").props.children).toBe(
            "2.0 MB",
        );
        expect(screen.getByTestId("attachment-tray-percent-uploading").props.children).toBe("42%");
        expect(
            screen.getByTestId("attachment-tray-progress-bar-uploading").props.style.width,
        ).toBe("42%");
        const removeUploading = screen.getByTestId("attachment-tray-remove-uploading");
        expect(removeUploading.props.accessibilityLabel).toBe("Cancel upload of exam.pdf");
        expect(screen.getByTestId("attachment-tray-reason-failed").props.children).toBeTruthy();
        expect(screen.getByText("Could not send contract.docx.")).toBeTruthy();
        expect(screen.getByText("The file is over the 100 MB limit.")).toBeTruthy();
        expect(screen.getByText("File type not accepted.")).toBeTruthy();
        expect(screen.queryByTestId("attachment-tray-retry-too-large")).toBeNull();
        expect(screen.queryByTestId("attachment-tray-retry-bad-type")).toBeNull();
        expect(screen.getByText("Up to 10 files · 100 MB per file")).toBeTruthy();

        await fireEvent.press(removeUploading);
        expect(onRemove).toHaveBeenCalledWith("uploading");
        await fireEvent.press(screen.getByTestId("attachment-tray-retry-failed"));
        expect(onRetry).toHaveBeenCalledWith("failed");
        for (const entry of items) {
            expect(
                positiveBorderWidths(screen.getByTestId(`attachment-tray-item-${entry.id}`).props.style),
            ).toEqual([]);
        }
    });

    it("translates the rejection reasons for pt-BR and shows the queue limit notice", async () => {
        setLocale("pt-BR");
        expect(
            attachmentReasonText({ kind: "too_large", limit: 104_857_600 }, "video.mp4", translate),
        ).toBe(translate("conversation.files.tooLarge", { limit: "100 MB" }));
        expect(
            attachmentReasonText({ kind: "type_not_accepted" }, "script.sh", translate),
        ).toBe(translate("conversation.files.typeNotAccepted"));
        expect(attachmentReasonText({ kind: "upload_failed" }, "exam.pdf", translate)).toBe(
            translate("conversation.files.uploadFailed", { name: "exam.pdf" }),
        );
        expect(attachmentReasonText({ kind: "queue_full" }, "", translate)).toBe(
            translate("conversation.files.queueFull"),
        );
        await render(
            <ThemeProvider>
                <I18nProvider>
                    <AttachmentTray
                        items={[]}
                        maxFileBytes={104_857_600}
                        notice={{ kind: "queue_full" }}
                        onRemove={jest.fn()}
                        onRetry={jest.fn()}
                    />
                </I18nProvider>
            </ThemeProvider>,
        );
        expect(screen.getByText(translate("conversation.files.queueFull"))).toBeTruthy();
    });
});

describe("useAttachmentQueue reply quoting", () => {
    it("quotes only the first of several files and keeps the quote on retry", async () => {
        const requests: Array<{ name: string; replyToMessageId: string | null }> = [];
        let failuresLeft = 1;
        const onUpload: AttachmentUploadHandler = async (request) => {
            requests.push({
                name: request.file.name,
                replyToMessageId: request.replyToMessageId ?? null,
            });
            if (request.file.name === "first.pdf" && failuresLeft > 0) {
                failuresLeft -= 1;
                throw new ConversationFileError(0, "network", "offline");
            }
        };
        const onReplyConsumed = jest.fn();
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    replyToMessageId: "msg_quote",
                    onUpload,
                    onReplyConsumed,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([
                picked({ name: "first.pdf" }),
                picked({ name: "second.pdf" }),
            ]);
        });
        let sent = true;
        await act(async () => {
            sent = await result.current.send();
        });
        expect(sent).toBe(false);
        expect(requests).toEqual([{ name: "first.pdf", replyToMessageId: "msg_quote" }]);
        expect(result.current.items[0]).toMatchObject({
            status: "failed",
            replyToMessageId: "msg_quote",
        });
        expect(result.current.items[1]).toMatchObject({
            status: "queued",
            replyToMessageId: null,
        });
        expect(onReplyConsumed).not.toHaveBeenCalled();
        const failedId = result.current.items[0]?.id ?? "";
        await act(async () => {
            result.current.retry(failedId);
        });
        await waitFor(() => expect(result.current.items).toHaveLength(0));
        expect(requests).toEqual([
            { name: "first.pdf", replyToMessageId: "msg_quote" },
            { name: "first.pdf", replyToMessageId: "msg_quote" },
            { name: "second.pdf", replyToMessageId: null },
        ]);
        expect(onReplyConsumed).toHaveBeenCalledTimes(1);
        expect(onReplyConsumed).toHaveBeenCalledWith("msg_quote");
    });

    it("does not quote the second file when the first one succeeded", async () => {
        const requests: Array<{ name: string; replyToMessageId: string | null }> = [];
        let secondFailures = 1;
        const onUpload: AttachmentUploadHandler = async (request) => {
            requests.push({
                name: request.file.name,
                replyToMessageId: request.replyToMessageId ?? null,
            });
            if (request.file.name === "second.pdf" && secondFailures > 0) {
                secondFailures -= 1;
                throw new ConversationFileError(0, "network", "offline");
            }
        };
        const onReplyConsumed = jest.fn();
        const { result } = await renderHook(
            () =>
                useAttachmentQueue({
                    ...baseQueueOptions,
                    replyToMessageId: "msg_quote",
                    onUpload,
                    onReplyConsumed,
                }),
            { wrapper },
        );
        await act(async () => {
            result.current.addFiles([
                picked({ name: "first.pdf" }),
                picked({ name: "second.pdf" }),
            ]);
        });
        let sent = true;
        await act(async () => {
            sent = await result.current.send();
        });
        expect(sent).toBe(false);
        expect(requests).toEqual([
            { name: "first.pdf", replyToMessageId: "msg_quote" },
            { name: "second.pdf", replyToMessageId: null },
        ]);
        expect(onReplyConsumed).toHaveBeenCalledWith("msg_quote");
        const failedId = result.current.items[0]?.id ?? "";
        await act(async () => {
            result.current.retry(failedId);
        });
        await waitFor(() => expect(result.current.items).toHaveLength(0));
        expect(requests[2]).toEqual({ name: "second.pdf", replyToMessageId: null });
        expect(onReplyConsumed).toHaveBeenCalledTimes(1);
    });
});
