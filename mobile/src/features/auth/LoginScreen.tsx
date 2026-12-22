import { useState } from "react";
import { useWindowDimensions, View } from "react-native";
import { useRouter } from "expo-router";
import { useI18n } from "../../i18n";
import { resolveOrgLanding, useSession } from "../../session";
import { sizes, spacing, typography } from "../../theme";
import { AppText, Button, PasswordField, TextField } from "../../ui";
import { AuthHead, AuthLayout, FormAlert, LinkButton } from "./AuthLayout";
import {
    firstInvalid,
    loginFailure,
    validEmail,
    type FieldErrors,
    type LoginField,
} from "./authForm";

const LOGIN_ORDER: LoginField[] = ["email", "password", "totp"];
const INLINE_FORGOT_MIN_WIDTH = 360;
const INLINE_FORGOT_MAX_FONT_SCALE = 1.3;
const FIELD_LABEL_BLOCK = typography.bodySm.lineHeight + spacing.sm;
const INLINE_FORGOT_ROW_TOP = sizes.minTapTarget - FIELD_LABEL_BLOCK;
const INLINE_FORGOT_LINK_PADDING_TOP = INLINE_FORGOT_ROW_TOP - spacing.sm;

export function LoginScreen() {
    const { translate } = useI18n();
    const { signInWithPassword, expired, clearExpiryNotice, lastOrgId } = useSession();
    const router = useRouter();
    const [email, setEmail] = useState("");
    const [password, setPassword] = useState("");
    const [totp, setTotp] = useState("");
    const [needsTotp, setNeedsTotp] = useState(false);
    const [fields, setFields] = useState<FieldErrors<LoginField>>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [sending, setSending] = useState(false);
    const { width, fontScale } = useWindowDimensions();
    const forgotInline =
        width >= INLINE_FORGOT_MIN_WIDTH && fontScale <= INLINE_FORGOT_MAX_FONT_SCALE;

    function fieldError(field: LoginField): string | undefined {
        const key = fields[field];
        return key === undefined ? undefined : translate(key);
    }

    async function submit(): Promise<void> {
        if (sending) return;
        const local: FieldErrors<LoginField> = {};
        if (!validEmail(email)) local.email = "login.emailInvalid";
        if (password === "") local.password = "login.emptyPassword";
        if (needsTotp && totp.trim() === "") local.totp = "login.totpRequired";
        const invalid = firstInvalid(LOGIN_ORDER, local);
        setBanner(null);
        setFields(local);
        if (invalid !== null) return;
        setSending(true);
        try {
            const session = await signInWithPassword(email, password, needsTotp ? totp : undefined);
            clearExpiryNotice();
            router.replace(resolveOrgLanding(session.orgs, lastOrgId));
        } catch (error) {
            const outcome = loginFailure(error, needsTotp && totp.trim() !== "");
            setNeedsTotp(outcome.needsTotp);
            setFields(outcome.fields);
            setBanner(outcome.banner === null ? null : translate(outcome.banner));
        } finally {
            setSending(false);
        }
    }

    const notice = expired ? translate("login.expiredBody") : null;

    return (
        <AuthLayout>
            <AuthHead
                eyebrow={translate("login.accountEyebrow")}
                title={translate("login.accountTitle")}
                subtitle={translate("login.accountSubtitle")}
            />
            {notice !== null && banner === null ? (
                <FormAlert testID="login-expired" tone="warn" message={notice} />
            ) : null}
            <FormAlert testID="login-alert" message={banner} />
            <View style={{ gap: spacing.xl }}>
                <View style={{ gap: spacing.lg }}>
                    <TextField
                        testID="login-email"
                        label={translate("login.emailLabel")}
                        value={email}
                        onChangeText={setEmail}
                        placeholder={translate("login.accountEmailPlaceholder")}
                        error={fieldError("email")}
                        keyboardType="email-address"
                        autoComplete="username"
                        autoCapitalize="none"
                        returnKeyType="next"
                        maxLength={320}
                    />
                    <View>
                        <View style={{ paddingTop: forgotInline ? INLINE_FORGOT_ROW_TOP : 0 }}>
                            <PasswordField
                                testID="login-password"
                                label={translate("login.passwordLabel")}
                                value={password}
                                onChangeText={setPassword}
                                placeholder={translate("login.accountPasswordPlaceholder")}
                                autoComplete="current-password"
                                autoCapitalize="none"
                                returnKeyType={needsTotp ? "next" : "done"}
                                onSubmitEditing={() => {
                                    if (!needsTotp) void submit();
                                }}
                                showPasswordLabel={translate("login.showPassword")}
                                hidePasswordLabel={translate("login.hidePassword")}
                                error={fieldError("password")}
                            />
                        </View>
                        <LinkButton
                            testID="login-forgot"
                            label={translate("login.forgotLink")}
                            align="right"
                            style={
                                forgotInline
                                    ? {
                                          position: "absolute",
                                          top: 0,
                                          right: 0,
                                          paddingTop: INLINE_FORGOT_LINK_PADDING_TOP,
                                      }
                                    : { marginTop: spacing.xs }
                            }
                            onPress={() => router.push("/password/forgot")}
                        />
                    </View>
                    {needsTotp ? (
                        <TextField
                            testID="login-totp"
                            label={translate("login.totpLabel")}
                            hint={translate("login.totpHint")}
                            value={totp}
                            onChangeText={setTotp}
                            error={fieldError("totp")}
                            keyboardType="number-pad"
                            autoComplete="one-time-code"
                            maxLength={10}
                            returnKeyType="done"
                            onSubmitEditing={() => void submit()}
                        />
                    ) : null}
                </View>
                <Button
                    testID="login-submit"
                    variant="primary"
                    fullWidth
                    loading={sending}
                    onPress={() => void submit()}
                >
                    {translate("login.accountSubmit")}
                </Button>
            </View>
            <View
                style={{
                    flexDirection: "row",
                    flexWrap: "wrap",
                    alignItems: "center",
                    justifyContent: "center",
                    gap: spacing.xs,
                }}
            >
                <AppText variant="bodySm" tone="muted">
                    {translate("login.noAccount")}
                </AppText>
                <LinkButton
                    testID="login-create-account"
                    label={translate("login.createAccount")}
                    onPress={() => router.push("/signup")}
                />
            </View>
        </AuthLayout>
    );
}
