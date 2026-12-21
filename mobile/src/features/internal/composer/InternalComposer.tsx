import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { spacing } from "../../../theme";
import { AppText, Button, TextField } from "../../../ui";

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
        if (!canSend) return;
        onSend(value.trim());
    };
    return (
        <View testID="internal-composer-form" style={{ gap: spacing.sm }}>
            <TextField
                testID="internal-composer"
                label={translate("internal.composerLabel")}
                value={value}
                onChangeText={onChange}
                placeholder={placeholder}
                disabled={readOnly}
                disabledReason={readOnly ? translate("internal.readOnly") : undefined}
                returnKeyType="send"
                onSubmitEditing={submit}
                rightSlot={
                    <Button
                        testID="internal-send"
                        variant="primary"
                        size="sm"
                        loading={sending}
                        disabled={!canSend}
                        onPress={submit}
                    >
                        {translate("internal.send")}
                    </Button>
                }
            />
            {error === null ? null : (
                <View role="alert" accessibilityLiveRegion="polite">
                    <AppText testID="internal-composer-error" variant="bodySm" tone="danger">
                        {error}
                    </AppText>
                </View>
            )}
        </View>
    );
}
