import { useEffect, useState } from "react";
import { useI18n } from "../../../i18n";
import { useSession } from "../../../session";
import { AppText, Button, PasswordField, Sheet, TextField } from "../../../ui";

export type BotReauthSheetProps = {
    visible: boolean;
    busy: boolean;
    error: string | null;
    onConfirm: (email: string, password: string) => void;
    onCancel: () => void;
};

export function BotReauthSheet({
    visible,
    busy,
    error,
    onConfirm,
    onCancel,
}: BotReauthSheetProps) {
    const { translate } = useI18n();
    const { session } = useSession();
    const defaultEmail = session?.user?.email ?? "";
    const [email, setEmail] = useState(defaultEmail);
    const [password, setPassword] = useState("");
    const canSubmit = !busy && password !== "" && email.trim() !== "";

    useEffect(() => {
        setEmail(defaultEmail);
    }, [defaultEmail]);

    useEffect(() => {
        if (!visible) setPassword("");
    }, [visible]);

    const submit = () => {
        if (!canSubmit) return;
        onConfirm(email.trim(), password);
    };

    return (
        <Sheet
            visible={visible}
            onClose={onCancel}
            title={translate("assistant.reauthTitle")}
            description={translate("assistant.reauthDescription")}
            closeLabel={translate("assistant.reauthCancel")}
            testID="bot-reauth-sheet"
            footer={
                <>
                    <Button
                        testID="bot-reauth-cancel"
                        variant="subtle"
                        size="sm"
                        disabled={busy}
                        onPress={onCancel}
                    >
                        {translate("assistant.reauthCancel")}
                    </Button>
                    <Button
                        testID="bot-reauth-confirm"
                        variant="primary"
                        size="sm"
                        loading={busy}
                        disabled={!canSubmit}
                        onPress={submit}
                    >
                        {translate("assistant.reauthConfirm")}
                    </Button>
                </>
            }
        >
            <TextField
                testID="bot-reauth-email"
                label={translate("assistant.reauthEmail")}
                value={email}
                onChangeText={setEmail}
                keyboardType="email-address"
                autoCapitalize="none"
                autoComplete="email"
                disabled={busy}
            />
            <PasswordField
                testID="bot-reauth-password"
                label={translate("assistant.reauthPassword")}
                value={password}
                onChangeText={setPassword}
                autoCapitalize="none"
                autoComplete="current-password"
                returnKeyType="done"
                onSubmitEditing={submit}
                disabled={busy}
                showPasswordLabel={translate("login.showPassword")}
                hidePasswordLabel={translate("login.hidePassword")}
            />
            {error === null ? null : (
                <AppText testID="bot-reauth-error" role="alert" tone="danger" variant="bodySm">
                    {error}
                </AppText>
            )}
        </Sheet>
    );
}
