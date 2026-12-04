import type { KeyboardEvent } from "react";
import {
    IconSend,
    SofaButton,
    SofaIcon,
    SofaIconButton,
    SofaTextarea,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

function IconPaperclip(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

export type InternalComposerProps = {
    value: string;
    sending: boolean;
    readOnly: boolean;
    placeholder: string;
    error: string | null;
    onChange: (value: string) => void;
    onSend: () => void;
};

export function InternalComposer({
    value,
    sending,
    readOnly,
    placeholder,
    error,
    onChange,
    onSend,
}: InternalComposerProps) {
    const { translate: t } = useI18n();
    const empty = value.trim() === "";
    const hint = readOnly ? t("internal.readOnly") : t("internal.attachDisabledHint");

    const submit = () => {
        if (empty || sending || readOnly) return;
        onSend();
    };

    const keyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
        if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            submit();
        }
    };

    return (
        <form
            className="poph-internal-composer"
            aria-label={t("internal.composerLabel")}
            onSubmit={(event) => {
                event.preventDefault();
                submit();
            }}
        >
            <div className="poph-internal-composer__row">
                <SofaIconButton
                    className="poph-internal-composer__attach"
                    label={t("internal.attachFile")}
                    size={36}
                    disabled
                    aria-describedby="poph-internal-composer-hint"
                    title={hint}
                >
                    <IconPaperclip size={15} aria-hidden="true" />
                </SofaIconButton>
                <SofaTextarea
                    className="poph-internal-composer__field"
                    rows={1}
                    resize="none"
                    value={value}
                    disabled={readOnly || sending}
                    aria-label={t("internal.composerLabel")}
                    aria-describedby="poph-internal-composer-hint"
                    placeholder={placeholder}
                    onChange={(event) => onChange(event.target.value)}
                    onKeyDown={keyDown}
                />
                <SofaButton
                    type="submit"
                    variant="primary"
                    size="md"
                    className="poph-internal-composer__send"
                    icon={<IconSend size={14} aria-hidden="true" />}
                    loading={sending}
                    disabled={empty || sending || readOnly}
                >
                    {t("internal.send")}
                </SofaButton>
            </div>
            <p className="poph-internal-composer__hint" id="poph-internal-composer-hint">
                {hint}
            </p>
            {error !== null && (
                <p className="poph-internal-composer__error" role="alert">
                    {error}
                </p>
            )}
        </form>
    );
}
