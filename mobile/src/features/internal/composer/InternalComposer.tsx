import { useI18n } from "../../../i18n";
import { MessageBar } from "../../messaging";

export type InternalComposerProps = {
    value: string;
    onChange: (value: string) => void;
    onSend: (text: string) => void;
    sending: boolean;
    readOnly: boolean;
    placeholder: string;
    error: string | null;
};

export function InternalComposer({
    value,
    onChange,
    onSend,
    sending,
    readOnly,
    placeholder,
    error,
}: InternalComposerProps) {
    const { translate } = useI18n();
    const canSend = !readOnly && !sending && value.trim() !== "";
    const submit = () => {
        const clean = value.trim();
        if (!canSend || clean === "") return;
        onSend(clean);
    };
    return (
        <MessageBar
            testID="internal-composer"
            inputTestID="internal-composer-input"
            sendTestID="internal-send"
            value={value}
            onChangeText={onChange}
            onSend={submit}
            sendLabel={translate("internal.send")}
            placeholder={placeholder}
            label={translate("internal.composerLabel")}
            sending={sending}
            canSend={canSend}
            submitOnEnter
            error={error}
            readOnly={readOnly}
            readOnlyNotice={translate("internal.readOnly")}
        />
    );
}
