import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { IconPause, IconSend } from "../../../icons";
import { spacing } from "../../../theme";
import { Button, TextField } from "../../../ui";

export type BotComposerProps = {
    value: string;
    streaming: boolean;
    disabled?: boolean;
    onChangeText: (value: string) => void;
    onSend: (text: string) => void;
    onStop: () => void;
};

export function BotComposer({
    value,
    streaming,
    disabled = false,
    onChangeText,
    onSend,
    onStop,
}: BotComposerProps) {
    const { translate } = useI18n();
    const text = value.trim();
    const canSend = !disabled && !streaming && text !== "";
    return (
        <View style={{ gap: spacing.md }}>
            <TextField
                testID="bot-composer"
                inputTestID="bot-composer-input"
                label={translate("assistant.composerLabel")}
                value={value}
                onChangeText={onChangeText}
                placeholder={translate("assistant.composerPlaceholder")}
                multiline
                numberOfLines={2}
                maxLength={16000}
                disabled={disabled}
            />
            {streaming ? (
                <Button
                    testID="bot-stop"
                    variant="secondary"
                    fullWidth
                    icon={<IconPause size={14} />}
                    onPress={onStop}
                >
                    {translate("assistant.stop")}
                </Button>
            ) : (
                <Button
                    testID="bot-send"
                    variant="primary"
                    fullWidth
                    icon={<IconSend size={14} />}
                    disabled={!canSend}
                    onPress={() => {
                        if (canSend) onSend(text);
                    }}
                >
                    {translate("assistant.send")}
                </Button>
            )}
        </View>
    );
}
