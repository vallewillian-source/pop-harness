import { useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { useI18n } from "../../i18n";
import { resolveOrgLanding, useSession } from "../../session";
import { spacing } from "../../theme";
import { AppText, Button, PasswordField, TextField } from "../../ui";
import { AuthHead, AuthLayout, Checkbox, FormAlert, LinkButton } from "./AuthLayout";
import {
    SIGNUP_ORDER,
    firstInvalid,
    signupFailure,
    validateSignup,
    type FieldErrors,
    type SignupField,
    type SignupValues,
} from "./authForm";

const EMPTY: SignupValues = {
    orgName: "",
    name: "",
    email: "",
    password: "",
    confirm: "",
    terms: false,
};

export function SignupScreen() {
    const { translate } = useI18n();
    const { signUp, lastOrgId } = useSession();
    const router = useRouter();
    const [values, setValues] = useState<SignupValues>(EMPTY);
    const [fields, setFields] = useState<FieldErrors<SignupField>>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    function change<Field extends SignupField>(field: Field, value: SignupValues[Field]): void {
        setValues((current) => ({ ...current, [field]: value }));
        if (fields[field] !== undefined) {
            setFields((current) => {
                const next = { ...current };
                delete next[field];
                return next;
            });
        }
    }

    function fieldError(field: SignupField): string | undefined {
        const key = fields[field];
        return key === undefined ? undefined : translate(key);
    }

    async function submit(): Promise<void> {
        if (sending) return;
        const local = validateSignup(values);
        setFields(local);
        setBanner(null);
        const invalid = firstInvalid(SIGNUP_ORDER, local);
        if (invalid !== null) {
            setBanner(translate("login.signupFieldsTitle"));
            return;
        }
        setSending(true);
        try {
            const session = await signUp({
                organization_name: values.orgName.trim(),
                display_name: values.name.trim(),
                email: values.email.trim(),
                password: values.password,
                accept_terms: values.terms,
            });
            router.replace(resolveOrgLanding(session.orgs, lastOrgId));
        } catch (error) {
            const outcome = signupFailure(error);
            setFields(outcome.fields);
            setBanner(outcome.banner === null ? null : translate(outcome.banner));
        } finally {
            setSending(false);
        }
    }

    const termsError = fieldError("terms");
    const termsText = `${translate("login.termsLead")} ${translate("login.legalTerms")} ${translate(
        "login.termsJoin",
    )} ${translate("login.legalPrivacy")}.`;
    const passwordHint = `${translate("login.passwordHint")} ${translate("login.passwordHintMore")}`;

    return (
        <AuthLayout>
            <AuthHead
                eyebrow={translate("login.signupEyebrow")}
                title={translate("login.signupTitle")}
                subtitle={translate("login.signupSubtitle")}
            />
            <FormAlert testID="signup-alert" message={banner} />
            <View style={{ gap: spacing.xl }}>
                <View style={{ gap: spacing.lg }}>
                    <AppText variant="labelCaps" tone="muted">
                        {translate("login.sectionCompany")}
                    </AppText>
                    <TextField
                        testID="signup-org"
                        label={translate("login.orgNameLabel")}
                        value={values.orgName}
                        onChangeText={(value) => change("orgName", value)}
                        placeholder={translate("login.orgNamePlaceholder")}
                        error={fieldError("orgName")}
                        autoComplete="organization"
                        maxLength={120}
                        returnKeyType="next"
                    />
                </View>
                <View style={{ gap: spacing.lg }}>
                    <AppText variant="labelCaps" tone="muted">
                        {translate("login.sectionAccess")}
                    </AppText>
                    <TextField
                        testID="signup-name"
                        label={translate("login.nameLabel")}
                        value={values.name}
                        onChangeText={(value) => change("name", value)}
                        placeholder={translate("login.namePlaceholder")}
                        error={fieldError("name")}
                        autoComplete="name"
                        maxLength={120}
                        returnKeyType="next"
                    />
                    <TextField
                        testID="signup-email"
                        label={translate("login.emailLabel")}
                        hint={translate("login.emailHint")}
                        value={values.email}
                        onChangeText={(value) => change("email", value)}
                        placeholder={translate("login.signupEmailPlaceholder")}
                        error={fieldError("email")}
                        keyboardType="email-address"
                        autoComplete="email"
                        autoCapitalize="none"
                        returnKeyType="next"
                        maxLength={320}
                    />
                    <PasswordField
                        testID="signup-password"
                        label={translate("login.passwordLabel")}
                        hint={passwordHint}
                        value={values.password}
                        onChangeText={(value) => change("password", value)}
                        placeholder={translate("login.signupPasswordPlaceholder")}
                        error={fieldError("password")}
                        autoComplete="new-password"
                        autoCapitalize="none"
                        returnKeyType="next"
                        showPasswordLabel={translate("login.showPassword")}
                        hidePasswordLabel={translate("login.hidePassword")}
                    />
                    <PasswordField
                        testID="signup-confirm"
                        label={translate("login.confirmLabel")}
                        value={values.confirm}
                        onChangeText={(value) => change("confirm", value)}
                        placeholder={translate("login.confirmPlaceholder")}
                        error={fieldError("confirm")}
                        autoComplete="new-password"
                        autoCapitalize="none"
                        returnKeyType="done"
                        onSubmitEditing={() => void submit()}
                        showPasswordLabel={translate("login.showConfirm")}
                        hidePasswordLabel={translate("login.hideConfirm")}
                    />
                </View>
                <View style={{ gap: spacing.xs }}>
                    <Checkbox
                        testID="signup-terms"
                        checked={values.terms}
                        onChange={(value) => change("terms", value)}
                        error={fields.terms !== undefined}
                        label={termsText}
                    >
                        <AppText variant="bodySm" tone="secondary">
                            {translate("login.termsLead")}{" "}
                            <AppText variant="bodySm" tone="accentInk">
                                {translate("login.legalTerms")}
                            </AppText>{" "}
                            {translate("login.termsJoin")}{" "}
                            <AppText variant="bodySm" tone="accentInk">
                                {translate("login.legalPrivacy")}
                            </AppText>
                            .
                        </AppText>
                    </Checkbox>
                    {termsError === undefined ? null : (
                        <AppText testID="signup-terms-error" variant="bodySm" tone="danger">
                            {termsError}
                        </AppText>
                    )}
                </View>
                <Button
                    testID="signup-submit"
                    variant="primary"
                    fullWidth
                    loading={sending}
                    onPress={() => void submit()}
                >
                    {translate("login.signupSubmit")}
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
                    {translate("login.haveAccount")}
                </AppText>
                <LinkButton
                    testID="signup-sign-in"
                    label={translate("login.signInLink")}
                    onPress={() => router.push("/login")}
                />
            </View>
        </AuthLayout>
    );
}
