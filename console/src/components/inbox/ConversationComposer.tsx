import {
    useEffect,
    useMemo,
    useRef,
    useState,
    type FormEvent,
    type KeyboardEvent,
} from "react";
import { IconSend, SofaButton, SofaIcon, SofaIconButton } from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { EmojiPicker } from "../emoji/EmojiPicker";
import { insertAtCursor, removeEmojiBackward } from "../emoji/insertAtCursor";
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
    onSend: (text: string) => Promise<boolean>;
};

export function ConversationComposer({
    canReply,
    closed,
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
    onSend,
}: ConversationComposerProps) {
    const { translate: t } = useI18n();
    const { draft, setDraft, clear } = useDraft(draftKey ?? null);
    const [pickerOpen, setPickerOpen] = useState(false);
    const field = useRef<HTMLTextAreaElement | null>(null);
    const pendingCaret = useRef<number | null>(null);
    const composerLabel = label ?? t("conversation.composerLabel");
    const locked = !canReply || closed || sending;
    const text = draft.trim();
    const characters = Array.from(draft).length;
    const bytes = messageByteLength(draft);
    const tooLong = bytes > LIMIT_SEND_BYTES;
    const whatsappWarning =
        channel === "whatsapp" && characters > WHATSAPP_CUT_CHARS && !tooLong;
    const touch = useMemo(usesTouchKeyboard, []);
    const canSend = canReply && !closed && !sending && text !== "" && !tooLong;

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
        label: t("conversation.attachFile"),
        enabled: false,
        visible: true,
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
        label: aiActive ? t("conversation.sendAndTakeover") : t("conversation.send"),
        dirty: text !== "",
        enabled: canSend,
        summary: aiActive ? t("conversation.sendAndTakeover") : t("conversation.send"),
        commit: { risk: "R2", destructive: false },
    });

    const resolvedHint =
        hint ??
        (closed
            ? t("conversation.closedComposerHint")
            : !canReply
              ? t("conversation.readOnlyHint")
              : aiActive
                ? t("conversation.composerAssumeHint")
                : t("conversation.composerHumanHint", { name: actorName }));

    const submit = async () => {
        if (!canSend) return;
        const sent = await onSend(text);
        if (sent) {
            clear();
            field.current?.focus();
            afterPaint(() => field.current?.focus());
        }
    };

    const submitForm = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        void submit();
    };

    const insertEmoji = (emoji: string) => {
        const element = field.current;
        const start = element?.selectionStart ?? draft.length;
        const end = element?.selectionEnd ?? start;
        const edit = insertAtCursor(draft, start, end, emoji);
        pendingCaret.current = edit.caret;
        setDraft(edit.value);
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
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
                <textarea
                    ref={field}
                    className="poph-conv-composer__field"
                    rows={1}
                    value={draft}
                    disabled={locked}
                    aria-label={composerLabel}
                    placeholder={
                        placeholder ??
                        (closed
                            ? t("conversation.composerClosedPlaceholder")
                            : t("conversation.composerPlaceholder"))
                    }
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={keyDown}
                />
                <div className="poph-conv-composer__actions">
                    <span className="poph-conv-composer__attach-wrap">
                        <SofaIconButton
                            size={32}
                            className="poph-conv-composer__attach"
                            label={t("conversation.attachUnavailable")}
                            title={t("conversation.attachUnavailable")}
                            disabled
                        >
                            <IconPaperclip />
                        </SofaIconButton>
                        <span className="poph-conv-composer__attach-note" role="note">
                            {t("conversation.attachUnavailable")}
                        </span>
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
                    {!closed && (
                        <SofaButton
                            type="submit"
                            variant="primary"
                            size="md"
                            className="poph-conv-composer__send"
                            icon={<IconSend size={14} aria-hidden="true" />}
                            loading={sending}
                            disabled={!canSend}
                            aria-label={
                                aiActive
                                    ? t("conversation.sendAndTakeover")
                                    : t("conversation.send")
                            }
                        >
                            <span className="poph-conv-composer__send-label">
                                {aiActive ? t("conversation.sendAndTakeover") : t("conversation.send")}
                            </span>
                        </SofaButton>
                    )}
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
            <EmojiPicker
                open={pickerOpen}
                onOpenChange={closePicker}
                onSelect={insertEmoji}
            />
        </form>
    );
}
