import { useI18n } from "../../../i18n";
import { MessageBar } from "../../messaging";

export type BotComposerProps = {
    value: string;
    streaming: boolean;
    disabled?: boolean;
    error?: string | null;
    onChangeText: (value: string) => void;
    onSend: (text: string) => void;
    onStop: () => void;
};

export function BotComposer({
    value,
    streaming,
    disabled = false,
    error = null,
    onChangeText,
    onSend,
    onStop,
}: BotComposerProps) {
    const { translate } = useI18n();
    const text = value.trim();
    const canSend = !disabled && !streaming && text !== "";
    const submit = () => {
        if (!canSend) return;
        onSend(text);
    };
    return (
        <MessageBar
            testID="bot-thread"
            inputTestID="bot-composer-input"
            sendTestID="bot-send"
            stopTestID="bot-stop"
            value={value}
            onChangeText={(next) => {
                if (!disabled) onChangeText(next);
            }}
            onSend={submit}
            sendLabel={translate("assistant.send")}
            placeholder={translate("assistant.composerPlaceholder")}
            label={translate("assistant.composerLabel")}
            canSend={canSend}
            error={error}
            stopLabel={streaming ? translate("assistant.stop") : undefined}
            onStop={streaming ? onStop : undefined}
        />
    );
}
