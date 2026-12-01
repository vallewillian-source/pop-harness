import { useRef, type ChangeEvent, type KeyboardEvent } from "react";
import {
    IconClose,
    IconSend,
    SofaButton,
    SofaIcon,
    SofaIconButton,
    SofaTextarea,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { readableSize } from "./helpers";

function IconPaperclip(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export type ComposerProps = {
    value: string;
    files: File[];
    sending: boolean;
    disabled: boolean;
    accept: string;
    error: string | null;
    fileError: string | null;
    onChange: (value: string) => void;
    onSend: () => void;
    onCancel: () => void;
    onFiles: (files: File[]) => void;
    onRemoveFile: (index: number) => void;
};

export function Composer({
    value,
    files,
    sending,
    disabled,
    accept,
    error,
    fileError,
    onChange,
    onSend,
    onCancel,
    onFiles,
    onRemoveFile,
}: ComposerProps) {
    const { translate } = useI18n();
    const inputRef = useRef<HTMLInputElement | null>(null);
    const typing = disabled || sending;

    const choose = (event: ChangeEvent<HTMLInputElement>) => {
        const chosen = Array.from(event.target.files ?? []);
        event.target.value = "";
        if (chosen.length > 0) onFiles(chosen);
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            onSend();
        }
    };

    return (
        <form
            className="poph-tst__composer"
            aria-label={translate("agentTestTab.composerLabel")}
            onSubmit={(event) => {
                event.preventDefault();
                onSend();
            }}
        >
            {files.length > 0 && (
                <ul className="poph-tst__queued" aria-label={translate("testChat.filesToSendLabel")}>
                    {files.map((file, index) => (
                        <li key={`${file.name}-${index}`} className="poph-tst__queued-item">
                            <span>
                                {file.name} · {readableSize(file.size)}
                            </span>
                            <button
                                type="button"
                                className="poph-tst__queued-remove"
                                aria-label={translate("testChat.removeFileLabel", { name: file.name })}
                                disabled={typing}
                                onClick={() => onRemoveFile(index)}
                            >
                                <IconClose size={12} aria-hidden="true" />
                            </button>
                        </li>
                    ))}
                </ul>
            )}

            <div className="poph-tst__composer-row">
                <input
                    ref={inputRef}
                    id="poph-tst-arquivos"
                    type="file"
                    aria-label={translate("agentTestTab.attachFile")}
                    multiple
                    accept={accept}
                    className="poph-tst__file-input"
                    disabled={typing}
                    onChange={choose}
                />
                <SofaIconButton
                    size={36}
                    className="poph-tst__attach"
                    label={translate("agentTestTab.attachFile")}
                    disabled={typing}
                    onClick={() => inputRef.current?.click()}
                >
                    <IconPaperclip size={15} aria-hidden="true" />
                </SofaIconButton>

                <SofaTextarea
                    className="poph-tst__field"
                    rows={1}
                    resize="none"
                    value={value}
                    disabled={disabled}
                    aria-label={translate("agentTestTab.composerLabel")}
                    aria-describedby="poph-tst-ajuda-anexo"
                    placeholder={translate("agentTestTab.placeholder")}
                    onChange={(event) => onChange(event.target.value)}
                    onKeyDown={keyDown}
                />

                {sending ? (
                    <SofaButton variant="secondary" size="md" onClick={onCancel}>
                        {translate("agentTestTab.cancelTurn")}
                    </SofaButton>
                ) : (
                    <SofaButton
                        type="submit"
                        variant="primary"
                        size="md"
                        icon={<IconSend size={14} aria-hidden="true" />}
                        disabled={disabled}
                    >
                        {translate("agentTestTab.send")}
                    </SofaButton>
                )}
            </div>

            <span id="poph-tst-ajuda-anexo" className="poph-tst__sr">
                {translate("agentTestTab.attachLabel")}
            </span>
            {fileError !== null && (
                <p className="poph-tst__composer-error" role="alert">
                    {fileError}
                </p>
            )}
            {error !== null && (
                <p className="poph-tst__composer-error" role="alert">
                    {error}
                </p>
            )}
        </form>
    );
}
