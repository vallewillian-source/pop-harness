import { useRef, useState, type ChangeEvent, type FormEvent, type KeyboardEvent } from "react";
import {
    IconClose,
    IconSend,
    SofaButton,
    SofaIcon,
    SofaIconButton,
    SofaTextarea,
} from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";

function IconPaperclip({ size = 15 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export const LIMIT_COMPOSER_FILE_BYTES = 16 * 1024 * 1024;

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
    onSend,
}: ConversationComposerProps) {
    const { translate: t } = useI18n();
    const [draft, setDraft] = useState("");
    const [files, setFiles] = useState<File[]>([]);
    const [fileError, setFileError] = useState<string | null>(null);
    const input = useRef<HTMLInputElement | null>(null);
    const composerLabel = label ?? t("conversation.composerLabel");
    const locked = !canReply || closed || sending;
    const text = draft.trim();
    const blocked = files.length > 0;
    const canSend = canReply && !closed && !sending && text !== "" && !blocked;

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
        enabled: !locked,
        onClick: () => input.current?.click(),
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

    const choose = (event: ChangeEvent<HTMLInputElement>) => {
        const chosen = Array.from(event.target.files ?? []);
        event.target.value = "";
        const tooLarge = chosen.find((file) => file.size > LIMIT_COMPOSER_FILE_BYTES);
        if (tooLarge !== undefined) {
            setFileError(t("conversation.uploadFailed", { name: tooLarge.name }));
        }
        const accepted = chosen.filter((file) => file.size <= LIMIT_COMPOSER_FILE_BYTES);
        if (accepted.length > 0) setFiles((previous) => [...previous, ...accepted]);
    };

    const submit = async () => {
        if (!canSend) return;
        const sent = await onSend(text);
        if (sent) setDraft("");
    };

    const submitForm = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        void submit();
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            void submit();
        }
    };

    return (
        <form
            className="poph-conv-composer"
            aria-label={composerLabel}
            onSubmit={submitForm}
        >
            {files.length > 0 && (
                <ul className="poph-conv-composer__queue">
                    {files.map((file, index) => (
                        <li className="poph-conv-composer__queued" key={`${file.name}-${index}`}>
                            <span className="poph-conv-composer__queued-name">{file.name}</span>
                            <button
                                type="button"
                                className="poph-conv-composer__queued-remove"
                                aria-label={t("conversation.removeAttachment", { name: file.name })}
                                disabled={sending}
                                onClick={() =>
                                    setFiles((previous) =>
                                        previous.filter((_, position) => position !== index),
                                    )
                                }
                            >
                                <IconClose size={12} aria-hidden="true" />
                            </button>
                        </li>
                    ))}
                </ul>
            )}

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

            <div className="poph-conv-composer__row">
                <input
                    ref={input}
                    className="poph-conv-composer__file"
                    type="file"
                    multiple
                    aria-label={t("conversation.attachFile")}
                    disabled={locked}
                    onChange={choose}
                />
                <SofaIconButton
                    size={36}
                    className="poph-conv-composer__attach"
                    label={t("conversation.attachFile")}
                    disabled={locked}
                    onClick={() => input.current?.click()}
                >
                    <IconPaperclip />
                </SofaIconButton>
                <SofaTextarea
                    className="poph-conv-composer__field"
                    rows={1}
                    resize="none"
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
                {!closed && (
                    <SofaButton
                        type="submit"
                        variant="primary"
                        size="md"
                        icon={<IconSend size={14} aria-hidden="true" />}
                        loading={sending}
                        disabled={!canSend}
                    >
                        {aiActive ? t("conversation.sendAndTakeover") : t("conversation.send")}
                    </SofaButton>
                )}
            </div>

            <p className="poph-conv-composer__hint">{resolvedHint}</p>
            {blocked && (
                <p className="poph-conv-composer__notice" role="status">
                    {t("conversation.attachmentPending")}
                </p>
            )}
            {fileError !== null && (
                <p className="poph-conv-composer__error" role="alert">
                    {fileError}
                </p>
            )}
            {error !== null && (
                <p className="poph-conv-composer__error" role="alert">
                    {error}
                </p>
            )}
        </form>
    );
}
