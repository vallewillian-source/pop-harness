import { useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { requestPasswordReset } from "@console/session/human";
import { useI18n } from "../../i18n";
import { spacing } from "../../theme";
import { Button, TextField } from "../../ui";
import { AuthHead, AuthLayout, FormAlert, LinkButton } from "./AuthLayout";
import { recoveryFailureKey, validEmail } from "./authForm";

export function ForgotPasswordScreen() {
    const { translate } = useI18n();
    const router = useRouter();
    const [email, setEmail] = useState("");
    const [error, setError] = useState<string | undefined>(undefined);
    const [banner, setBanner] = useState<string | null>(null);
    const [sentTo, setSentTo] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    async function submit(): Promise<void> {
        if (sending) return;
        setBanner(null);
        if (!validEmail(email)) {
            setError(translate("login.emailInvalid"));
            return;
        }
        setError(undefined);
        setSending(true);
        try {
            await requestPasswordReset(email.trim());
            setSentTo(email.trim());
        } catch (failure) {
            const key = recoveryFailureKey(failure);
            setBanner(translate(key === "login.resetInvalid" ? "login.emailInvalid" : key));
        } finally {
            setSending(false);
        }
    }

    return (
        <AuthLayout>
            <AuthHead
                eyebrow={translate("login.forgotEyebrow")}
                title={translate(sentTo === null ? "login.forgotTitle" : "login.forgotSentTitle")}
                subtitle={
                    sentTo === null
                        ? translate("login.forgotSubtitle")
                        : translate("login.forgotSentBody", { email: sentTo })
                }
            />
            {sentTo === null ? (
                <>
                    <FormAlert testID="forgot-alert" message={banner} />
                    <View style={{ gap: spacing.lg }}>
                        <TextField
                            testID="forgot-email"
                            label={translate("login.emailLabel")}
                            value={email}
                            onChangeText={setEmail}
                            placeholder={translate("login.accountEmailPlaceholder")}
                            error={error}
                            keyboardType="email-address"
                            autoComplete="username"
                            autoCapitalize="none"
                            returnKeyType="done"
                            maxLength={320}
                            onSubmitEditing={() => void submit()}
                        />
                    </View>
                    <Button
                        testID="forgot-submit"
                        variant="primary"
                        fullWidth
                        loading={sending}
                        onPress={() => void submit()}
                    >
                        {translate("login.forgotSubmit")}
                    </Button>
                </>
            ) : null}
            <View style={{ alignItems: "center" }}>
                <LinkButton
                    testID="forgot-back"
                    label={translate("login.backToLogin")}
                    onPress={() => router.replace("/login")}
                />
            </View>
        </AuthLayout>
    );
}
