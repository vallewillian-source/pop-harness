import { useRef, useState, type ChangeEvent, type FormEvent, type KeyboardEvent } from "react";
import {
    IconClose,
    IconPause,
    IconSend,
    SofaButton,
    SofaIcon,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";

export const LIMIT_ASSISTANT_FILE_BYTES = 16 * 1024 * 1024;

function IconPaperclip({ size = 15 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export type AssistantComposerProps = {
    value: string;
    streaming: boolean;
    disabled?: boolean;
    onValueChange: (value: string) => void;
    onSend: (text: string) => Promise<boolean>;
    onStop: () => void;
};

export function AssistantComposer({
    value,
    streaming,
    disabled = false,
    onValueChange,
    onSend,
    onStop,
}: AssistantComposerProps) {
    const { translate: t } = useI18n();
    const [files, setFiles] = useState<File[]>([]);
    const [fileError, setFileError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);
    const sendingRef = useRef(false);
    const input = useRef<HTMLInputElement | null>(null);
    const text = value.trim();
    const locked = disabled || sending;
    const blocked = files.length > 0;
    const canSend = !locked && !streaming && text !== "" && !blocked;

    const affordanceRef = useAffordance({
        id: "assistant.composer",
        kind: "text",
        label: t("assistant.composerLabel"),
        value: value,
        enabled: !locked && !streaming,
        summary: t("assistant.composerLabel"),
        onChange: (next) => onValueChange(String(next)),
    });

    const choose = (event: ChangeEvent<HTMLInputElement>) => {
        const chosen = Array.from(event.target.files ?? []);
        event.target.value = "";
        const tooLarge = chosen.find((file) => file.size > LIMIT_ASSISTANT_FILE_BYTES);
        if (tooLarge !== undefined) {
            setFileError(t("assistant.attachmentsPending"));
        }
        const accepted = chosen.filter((file) => file.size <= LIMIT_ASSISTANT_FILE_BYTES);
        if (accepted.length > 0) setFiles((previous) => [...previous, ...accepted]);
    };

    const submit = async () => {
        if (!canSend || sendingRef.current) return;
        sendingRef.current = true;
        setSending(true);
        try {
            const sent = await onSend(text);
            if (sent) onValueChange("");
        } finally {
            sendingRef.current = false;
            setSending(false);
        }
    };

    const submitForm = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        void submit();
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key !== "Enter") return;
        if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        if (event.shiftKey) return;
        event.preventDefault();
        void submit();
    };

    return (
        <form className="poph-assistant__composer" aria-label={t("assistant.composerLabel")} onSubmit={submitForm}>
            {files.length > 0 && (
                <ul className="poph-assistant__composer-queue">
                    {files.map((file, index) => (
                        <li className="poph-assistant__composer-file" key={`${file.name}-${index}`}>
                            <span>{file.name}</span>
                            <button
                                type="button"
                                className="poph-assistant__composer-remove"
                                aria-label={t("assistant.removeAttachment", { name: file.name })}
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
            <textarea
                ref={affordanceRef as (node: HTMLTextAreaElement | null) => void}
                className="poph-assistant__field"
                rows={2}
                value={value}
                disabled={locked}
                aria-label={t("assistant.composerLabel")}
                placeholder={t("assistant.composerPlaceholder")}
                onChange={(event) => onValueChange(event.target.value)}
                onKeyDown={keyDown}
            />
            <div className="poph-assistant__composer-row">
                <input
                    ref={input}
                    className="poph-assistant__composer-input"
                    type="file"
                    multiple
                    aria-label={t("assistant.attach")}
                    disabled={locked || streaming}
                    onChange={choose}
                />
                <SofaIconButton
                    size={32}
                    className="poph-assistant__composer-attach"
                    label={t("assistant.attach")}
                    disabled={locked || streaming}
                    onClick={() => input.current?.click()}
                >
                    <IconPaperclip />
                </SofaIconButton>
                {streaming ? (
                    <SofaButton
                        type="button"
                        variant="secondary"
                        size="sm"
                        icon={<IconPause size={13} aria-hidden="true" />}
                        onClick={onStop}
                    >
                        {t("assistant.stop")}
                    </SofaButton>
                ) : (
                    <SofaButton
                        type="submit"
                        variant="primary"
                        size="sm"
                        icon={<IconSend size={13} aria-hidden="true" />}
                        loading={sending}
                        disabled={!canSend}
                    >
                        {t("assistant.send")}
                    </SofaButton>
                )}
            </div>
            {blocked && (
                <p className="poph-assistant__composer-notice" role="status">
                    {t("assistant.attachmentsPending")}
                </p>
            )}
            {fileError !== null && (
                <p className="poph-assistant__composer-error" role="alert">
                    {fileError}
                </p>
            )}
        </form>
    );
}
