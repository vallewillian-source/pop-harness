import {
    useCallback,
    useEffect,
    useId,
    useMemo,
    useRef,
    useState,
    type ClipboardEvent,
    type DragEvent,
    type FormEvent,
    type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { IconSend, SofaButton, SofaIcon, SofaIconButton } from "@sofacoding/sofa-ui";
import { ACCEPTED_FILE_ACCEPT, DEFAULT_MAX_FILE_BYTES, formatFileLimit } from "../../api/conversationFiles";
import { isReplyTargetNotFoundError, type ReplySendOutcome } from "../../api/conversation";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import type { ReplySummaryContext } from "../../replies/types";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { EmojiPicker } from "../emoji/EmojiPicker";
import { insertAtCursor, removeEmojiBackward } from "../emoji/insertAtCursor";
import { AttachmentQueue, useAttachmentQueue, type AttachmentUploadHandler } from "./AttachmentQueue";
import { ReplyBanner } from "./ReplyBanner";
import { useDraft } from "./useDrafts";

const LIMIT_SEND_BYTES = 16 * 1024;
const COUNTER_FROM = 3500;
const WHATSAPP_CUT_CHARS = 4000;
const MAX_VISIBLE_LINES = 8;

function IconPaperclip({ size = 15 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

function IconSmile({ size = 16 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <path d="M8.5 14.5a4.5 4.5 0 0 0 7 0" />
            <path d="M9 9.5h.01M15 9.5h.01" />
        </SofaIcon>
    );
}

function afterPaint(callback: () => void) {
    if (typeof globalThis.requestAnimationFrame === "function") {
        globalThis.requestAnimationFrame(callback);
    } else {
        globalThis.setTimeout(callback, 0);
    }
}

export function shouldSendOnEnter(input: {
    key: string;
    shiftKey: boolean;
    composing: boolean;
    touch: boolean;
}): boolean {
    return (
        input.key === "Enter" && !input.shiftKey && !input.composing && !input.touch
    );
}

export function messageByteLength(text: string): number {
    return new TextEncoder().encode(text).length;
}

function usesTouchKeyboard(): boolean {
    try {
        const coarse = globalThis.matchMedia?.("(pointer: coarse)").matches === true;
        return coarse || (globalThis.navigator?.maxTouchPoints ?? 0) > 0;
    } catch {
        return false;
    }
}

export type ConversationComposerProps = {
    canReply: boolean;
    closed: boolean;
    reopenOnSend?: boolean;
    autoFocus?: boolean;
    aiActive: boolean;
    actorName: string;
    sending: boolean;
    error: string | null;
    conflict: boolean;
    onReload: () => void;
    label?: string;
    placeholder?: string;
    hint?: string;
    draftKey?: string;
    channel?: string | null;
    readOnlyHint?: string;
    replyContext?: ReplySummaryContext;
    onSend: (text: string, replyToMessageId?: string) => Promise<ReplySendOutcome>;
    onUploadFile?: AttachmentUploadHandler;
};

async function unavailableUpload(): Promise<never> {
    throw new Error("file upload is unavailable");
}

export function ConversationComposer({
    canReply,
    closed,
    reopenOnSend = false,
    autoFocus = false,
    aiActive,
    actorName,
    sending,
    error,
    conflict,
    onReload,
    label,
    placeholder,
    hint,
    draftKey,
    channel = null,
    readOnlyHint,
    replyContext,
    onSend,
    onUploadFile,
}: ConversationComposerProps) {
    const { translate: t } = useI18n();
    const { draft, reply, setDraft, clearText, clearReply } = useDraft(draftKey ?? null);
    const [pickerOpen, setPickerOpen] = useState(false);
    const [replyError, setReplyError] = useState<string | null>(null);
    const uiConfig = useUiConfig();
    const maxFileBytes =
        Number.isFinite(uiConfig.max_file_bytes) && uiConfig.max_file_bytes > 0
            ? uiConfig.max_file_bytes
            : DEFAULT_MAX_FILE_BYTES;
    const attachHintId = useId();
    const field = useRef<HTMLTextAreaElement | null>(null);
    const fileInput = useRef<HTMLInputElement | null>(null);
    const pendingCaret = useRef<number | null>(null);
    const draftRef = useRef(draft);
    draftRef.current = draft;
    const replyRef = useRef(reply);
    replyRef.current = reply;
    const composerLabel = label ?? t("conversation.composerLabel");
    const locked = !canReply || (closed && !reopenOnSend) || sending;
    const text = draft.trim();
    const characters = Array.from(draft).length;
    const bytes = messageByteLength(draft);
    const tooLong = bytes > LIMIT_SEND_BYTES;
    const whatsappWarning =
        channel === "whatsapp" && characters > WHATSAPP_CUT_CHARS && !tooLong;
    const touch = useMemo(usesTouchKeyboard, []);
    const filesEnabled = channel === "whatsapp" || channel === "internal";
    const attachEnabled = filesEnabled && canReply && (!closed || reopenOnSend);
    const attachDisabledReason = !filesEnabled
        ? t("conversation.attachUnavailable")
        : closed && !reopenOnSend
          ? t("conversation.closedComposerHint")
          : !canReply
            ? (readOnlyHint ?? t("conversation.readOnlyHint"))
            : "";
    const pickerHint = t("conversation.files.pickerHint", {
        limit: formatFileLimit(maxFileBytes),
    });
    const queue = useAttachmentQueue({
        enabled: filesEnabled,
        maxFileBytes,
        resetKey: draftKey ?? "",
        text: draft,
        replyToMessageId: reply?.message_id ?? null,
        onUpload: onUploadFile ?? unavailableUpload,
        onSendText: onSend,
        onTextConsumed: (sentText) => {
            if (draftRef.current.trim() === sentText.trim()) {
                clearText();
                afterPaint(() => field.current?.focus());
            }
        },
        onReplyConsumed: clearReply,
        onReplyTargetGone: () => {
            clearReply();
        },
    });
    const queueEmpty = queue.items.length === 0;
    const sendLabel = reopenOnSend
        ? t("conversation.sendAndReopen")
        : aiActive
          ? t("conversation.sendAndTakeover")
          : t("conversation.send");
    const canSend =
        canReply &&
        (!closed || reopenOnSend) &&
        !sending &&
        !queue.uploading &&
        !tooLong &&
        (queueEmpty
            ? text !== ""
            : queue.hasFiles && !queue.hasRejected);

    useEffect(() => {
        if (pendingCaret.current !== null) {
            const caret = pendingCaret.current;
            pendingCaret.current = null;
            const element = field.current;
            element?.focus();
            element?.setSelectionRange(caret, caret);
        }
        const element = field.current;
        if (element === null) return;
        const line = Number.parseFloat(globalThis.getComputedStyle(element).lineHeight) || 20;
        element.style.height = "auto";
        const full = element.scrollHeight || line;
        element.style.height = `${Math.max(line, Math.min(full, line * MAX_VISIBLE_LINES))}px`;
        element.style.overflowY = full > line * MAX_VISIBLE_LINES ? "auto" : "hidden";
    }, [draft]);

    useEffect(() => {
        setReplyError(null);
    }, [draftKey]);

    useEffect(() => {
        if (reply !== null) {
            setReplyError(null);
            field.current?.focus();
            afterPaint(() => field.current?.focus());
        }
    }, [reply, draftKey]);

    useEffect(() => {
        if (!autoFocus) return;
        const element = field.current;
        if (element === null || element.disabled) return;
        element.focus();
        const caret = element.value.length;
        element.setSelectionRange(caret, caret);
        afterPaint(() => {
            const current = field.current;
            if (current !== null && !current.disabled) current.focus();
        });
    }, [autoFocus, draftKey]);

    const cancelReply = useCallback(() => {
        clearReply();
        setReplyError(null);
        field.current?.focus();
        afterPaint(() => field.current?.focus());
    }, [clearReply]);

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== "Escape" || event.defaultPrevented) return;
            if (pickerOpen) return;
            const target = event.target as HTMLElement | null;
            if (
                typeof target?.closest === "function" &&
                target.closest(
                    '[role="menu"], [role="dialog"], [role="listbox"], [role="tooltip"]',
                ) !== null
            ) {
                return;
            }
            if (
                document.querySelector('[role="menu"], [role="dialog"], [role="listbox"]') !== null
            ) {
                return;
            }
            if (replyRef.current === null) return;
            event.preventDefault();
            cancelReply();
        };
        window.addEventListener("keydown", onKeyDown);
        return () => window.removeEventListener("keydown", onKeyDown);
    }, [cancelReply, pickerOpen]);

    useAffordance({
        id: "inbox.composer",
        kind: "text",
        label: composerLabel,
        value: draft,
        enabled: !locked,
        onChange: (value) => setDraft(String(value)),
    });

    useAffordance({
        id: "inbox.attach",
        kind: "button",
        label: attachEnabled ? t("conversation.attachFile") : attachDisabledReason,
        enabled: attachEnabled,
        visible: true,
        onClick: () => fileInput.current?.click(),
    });

    useAffordance({
        id: "inbox.emoji",
        kind: "button",
        label: t("conversation.emojiButton"),
        enabled: !locked,
        onClick: () => setPickerOpen(true),
    });

    useAffordance({
        id: "inbox.send",
        kind: "commit",
        label: sendLabel,
        dirty: text !== "" || !queueEmpty,
        enabled: canSend,
        summary: sendLabel,
        commit: { risk: "R2", destructive: false },
    });

    const resolvedHint =
        reply !== null
            ? t("conversation.reply.hint")
            : !queueEmpty &&
                queue.hasFiles &&
                !queue.hasRejected &&
                canReply &&
                (!closed || reopenOnSend)
              ? t("conversation.files.captionHint")
              : hint ??
                (reopenOnSend && canReply
                    ? t("conversation.composerReopenHint")
                    : closed
                      ? t("conversation.closedComposerHint")
                      : !canReply
                        ? (readOnlyHint ?? t("conversation.readOnlyHint"))
                        : aiActive
                          ? t("conversation.composerAssumeHint")
                          : t("conversation.composerHumanHint", { name: actorName }));

    const submit = async () => {
        if (!canSend) return;
        setReplyError(null);
        if (!queueEmpty) {
            const settled = await queue.send();
            if (settled) {
                field.current?.focus();
                afterPaint(() => field.current?.focus());
            }
            return;
        }
        const activeReply = reply;
        let sent: ReplySendOutcome;
        try {
            sent =
                activeReply !== null
                    ? await onSend(text, activeReply.message_id)
                    : await onSend(text);
        } catch (failure) {
            if (!isReplyTargetNotFoundError(failure)) throw failure;
            sent = "reply_target_not_found";
        }
        if (sent === true) {
            clearText();
            if (activeReply !== null) clearReply();
            field.current?.focus();
            afterPaint(() => field.current?.focus());
        } else if (sent === "reply_target_not_found") {
            clearReply();
            setReplyError(t("conversation.reply.targetGone"));
            field.current?.focus();
            afterPaint(() => field.current?.focus());
        }
    };

    const submitForm = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        void submit();
    };

    const enrollFiles = (files: FileList | File[] | null) => {
        if (!attachEnabled || files === null || files.length === 0) return;
        queue.addFiles(Array.from(files));
    };

    const dragOver = (event: DragEvent<HTMLFormElement>) => {
        if (event.dataTransfer.types.includes("Files")) event.preventDefault();
    };

    const dropped = (event: DragEvent<HTMLFormElement>) => {
        if (event.dataTransfer.files.length === 0) return;
        event.preventDefault();
        enrollFiles(event.dataTransfer.files);
    };

    const pasted = (event: ClipboardEvent<HTMLTextAreaElement>) => {
        if (event.clipboardData.files.length === 0 || !attachEnabled) return;
        event.preventDefault();
        enrollFiles(event.clipboardData.files);
    };

    const insertEmoji = (emoji: string) => {
        const element = field.current;
        const start = element?.selectionStart ?? draft.length;
        const end = element?.selectionEnd ?? start;
        const edit = insertAtCursor(draft, start, end, emoji);
        pendingCaret.current = edit.caret;
        setDraft(edit.value);
    };

    const keyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key === "Backspace") {
            const element = event.currentTarget;
            if (element.selectionStart === element.selectionEnd) {
                const edit = removeEmojiBackward(element.value, element.selectionStart);
                if (edit !== null) {
                    event.preventDefault();
                    pendingCaret.current = edit.caret;
                    setDraft(edit.value);
                    return;
                }
            }
        }
        if (
            shouldSendOnEnter({
                key: event.key,
                shiftKey: event.shiftKey,
                composing:
                    event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229,
                touch,
            })
        ) {
            event.preventDefault();
            void submit();
        }
    };

    const closePicker = (open: boolean) => {
        setPickerOpen(open);
        if (!open) {
            afterPaint(() => field.current?.focus());
        }
    };

    return (
        <form
            className="poph-conv-composer"
            aria-label={composerLabel}
            onSubmit={submitForm}
            onDragOver={dragOver}
            onDrop={dropped}
        >
            {conflict && (
                <div className="poph-conv-composer__conflict" role="alert">
                    <span className="poph-conv-composer__conflict-text">
                        {t("conversation.conflictReloading")}
                    </span>
                    <span className="poph-conv-composer__conflict-note">
                        {t("conversation.conflictDraftPreserved")}
                    </span>
                    <SofaButton variant="subtle" size="sm" onClick={onReload}>
                        {t("conversation.conflictReload")}
                    </SofaButton>
                </div>
            )}

            <div className="poph-conv-composer__frame">
                {reply !== null && (
                    <ReplyBanner
                        target={reply}
                        context={replyContext}
                        onCancel={cancelReply}
                    />
                )}
                <AttachmentQueue
                    items={queue.items}
                    maxFileBytes={maxFileBytes}
                    notice={queue.notice}
                    onRemove={queue.remove}
                    onRetry={queue.retry}
                />
                <div className="poph-conv-composer__row">
                    <textarea
                        ref={field}
                        className="poph-conv-composer__field"
                        rows={1}
                        value={draft}
                        disabled={locked}
                        aria-label={composerLabel}
                        placeholder={
                            placeholder ??
                            (closed && reopenOnSend
                                ? t("conversation.composerReopenPlaceholder")
                                : closed
                                  ? t("conversation.composerClosedPlaceholder")
                                  : t("conversation.composerPlaceholder"))
                        }
                        onChange={(event) => setDraft(event.target.value)}
                        onKeyDown={keyDown}
                        onPaste={pasted}
                    />
                    <div className="poph-conv-composer__actions">
                        <span className="poph-conv-composer__attach-wrap">
                            <SofaIconButton
                                size={32}
                                className="poph-conv-composer__attach"
                                label={attachEnabled ? t("conversation.attachFile") : attachDisabledReason}
                                title={attachEnabled ? pickerHint : attachDisabledReason}
                                disabled={!attachEnabled}
                                aria-disabled={!attachEnabled}
                                aria-describedby={attachEnabled ? attachHintId : undefined}
                                onClick={() => fileInput.current?.click()}
                            >
                                <IconPaperclip />
                            </SofaIconButton>
                            {!attachEnabled && !filesEnabled && (
                                <span className="poph-visually-hidden" role="note">
                                    {attachDisabledReason}
                                </span>
                            )}
                            {attachEnabled && (
                                <>
                                    <input
                                        ref={fileInput}
                                        className="poph-visually-hidden"
                                        type="file"
                                        multiple
                                        accept={ACCEPTED_FILE_ACCEPT}
                                        tabIndex={-1}
                                        aria-hidden="true"
                                        onChange={(event) => {
                                            const files = Array.from(event.currentTarget.files ?? []);
                                            event.currentTarget.value = "";
                                            queue.addFiles(files);
                                        }}
                                    />
                                    <span
                                        id={attachHintId}
                                        className="poph-visually-hidden"
                                        role="note"
                                    >
                                        {pickerHint}
                                    </span>
                                </>
                            )}
                        </span>
                        <SofaIconButton
                            size={32}
                            className="poph-conv-composer__emoji"
                            label={t("conversation.emojiButton")}
                            disabled={locked}
                            onClick={() => setPickerOpen(true)}
                        >
                            <IconSmile />
                        </SofaIconButton>
                        {(!closed || reopenOnSend) && (
                            <SofaButton
                                type="submit"
                                variant="primary"
                                size="md"
                                className="poph-conv-composer__send"
                                icon={<IconSend size={14} aria-hidden="true" />}
                                loading={sending || queue.uploading}
                                disabled={!canSend}
                                aria-label={sendLabel}
                            >
                                <span className="poph-conv-composer__send-label">{sendLabel}</span>
                            </SofaButton>
                        )}
                    </div>
                </div>
            </div>

            <div className="poph-conv-composer__meta">
                <p className="poph-conv-composer__hint">{resolvedHint}</p>
                {characters >= COUNTER_FROM && (
                    <span className="poph-conv-composer__counter" aria-live="polite">
                        {t("conversation.composerCharacterCount", {
                            count: characters,
                            limit: LIMIT_SEND_BYTES,
                        })}
                    </span>
                )}
            </div>
            {whatsappWarning && (
                <p className="poph-conv-composer__notice" role="status">
                    {t("conversation.composerWhatsappWarning")}
                </p>
            )}
            {tooLong && (
                <p className="poph-conv-composer__error" role="alert">
                    {t("conversation.composerTooLong")}
                </p>
            )}
            {error !== null && (
                <p className="poph-conv-composer__error" role="alert">
                    {error}
                </p>
            )}
            {replyError !== null && (
                <p className="poph-conv-composer__error" role="alert">
                    {replyError}
                </p>
            )}
            <EmojiPicker
                open={pickerOpen}
                onOpenChange={closePicker}
                onSelect={insertEmoji}
            />
        </form>
    );
}
