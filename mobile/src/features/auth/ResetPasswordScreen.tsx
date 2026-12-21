import { useState } from "react";
import { View } from "react-native";
import { useLocalSearchParams, useRouter } from "expo-router";
import { resetPassword } from "@console/session/human";
import { useI18n } from "../../i18n";
import { spacing } from "../../theme";
import { Button, PasswordField } from "../../ui";
import { AuthHead, AuthLayout, FormAlert, LinkButton } from "./AuthLayout";
import { passwordFits, readResetToken, recoveryFailureKey } from "./authForm";

export function ResetPasswordScreen() {
    const { translate } = useI18n();
    const router = useRouter();
    const params = useLocalSearchParams<{ token?: string | string[] }>();
    const token = readResetToken(params.token);
    const [password, setPassword] = useState("");
    const [confirm, setConfirm] = useState("");
    const [errors, setErrors] = useState<{ password?: string; confirm?: string }>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [expiredLink, setExpiredLink] = useState(false);
    const [done, setDone] = useState(false);
    const [sending, setSending] = useState(false);

    async function submit(): Promise<void> {
        if (sending || token === null) return;
        setBanner(null);
        const next: { password?: string; confirm?: string } = {};
        if (!passwordFits(password)) next.password = translate("login.passwordLength");
        if (confirm === "") next.confirm = translate("login.confirmRequired");
        else if (confirm !== password) next.confirm = translate("login.confirmMismatch");
        setErrors(next);
        if (next.password !== undefined || next.confirm !== undefined) return;
        setSending(true);
        try {
            await resetPassword(token, password);
            setDone(true);
        } catch (failure) {
            const key = recoveryFailureKey(failure);
            setExpiredLink(key === "login.resetInvalid");
            setBanner(translate(key));
        } finally {
            setSending(false);
        }
    }

    const passwordHint = `${translate("login.passwordHint")} ${translate("login.passwordHintMore")}`;

    return (
        <AuthLayout>
            <AuthHead
                eyebrow={translate("login.resetEyebrow")}
                title={translate(done ? "login.resetDoneTitle" : "login.resetTitle")}
                subtitle={translate(done ? "login.resetDoneBody" : "login.resetSubtitle")}
            />
            {token === null && !done ? (
                <FormAlert testID="reset-missing" tone="warn" message={translate("login.resetMissing")} />
            ) : null}
            {token !== null && !done ? (
                <View style={{ gap: spacing.xl }}>
                    <FormAlert testID="reset-alert" message={banner} />
                    <View style={{ gap: spacing.lg }}>
                        <PasswordField
                            testID="reset-password"
                            label={translate("login.newPasswordLabel")}
                            hint={passwordHint}
                            value={password}
                            onChangeText={setPassword}
                            placeholder={translate("login.signupPasswordPlaceholder")}
                            error={errors.password}
                            autoComplete="new-password"
                            autoCapitalize="none"
                            returnKeyType="next"
                            showPasswordLabel={translate("login.showPassword")}
                            hidePasswordLabel={translate("login.hidePassword")}
                        />
                        <PasswordField
                            testID="reset-confirm"
                            label={translate("login.confirmLabel")}
                            value={confirm}
                            onChangeText={setConfirm}
                            placeholder={translate("login.confirmPlaceholder")}
                            error={errors.confirm}
                            autoComplete="new-password"
                            autoCapitalize="none"
                            returnKeyType="done"
                            onSubmitEditing={() => void submit()}
                            showPasswordLabel={translate("login.showConfirm")}
                            hidePasswordLabel={translate("login.hideConfirm")}
                        />
                    </View>
                    <Button
                        testID="reset-submit"
                        variant="primary"
                        fullWidth
                        loading={sending}
                        onPress={() => void submit()}
                    >
                        {translate("login.resetSubmit")}
                    </Button>
                </View>
            ) : null}
            <View style={{ alignItems: "center" }}>
                {(token === null || expiredLink) && !done ? (
                    <LinkButton
                        testID="reset-request-new"
                        label={translate("login.requestNewLink")}
                        onPress={() => router.push("/password/forgot")}
                    />
                ) : (
                    <LinkButton
                        testID="reset-back"
                        label={translate("login.backToLogin")}
                        onPress={() => router.replace("/login")}
                    />
                )}
            </View>
        </AuthLayout>
    );
}
