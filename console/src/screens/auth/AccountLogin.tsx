import { useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { SofaButton, SofaField, SofaInput } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { resolveDefaultOrgPath, useSession } from "../../session/Session";
import {
    AccountLayout,
    AuthCard,
    AuthCardHead,
    FormAlert,
    SecretInput,
    controlProps,
    focusField,
} from "./AuthLayout";
import {
    firstInvalid,
    loginFailure,
    validEmail,
    type FieldErrors,
    type LoginField,
} from "./authForm";
import { signupPathFromSearch } from "./plans";

const FIELD_IDS: Record<LoginField, string> = {
    email: "poph-auth-email",
    password: "poph-auth-password",
    totp: "poph-auth-totp",
};

export function AccountLogin() {
    const { translate } = useI18n();
    const { signInWithPassword, expired, clearExpiryNotice } = useSession();
    const navigate = useNavigate();
    const [searchParams] = useSearchParams();
    const [email, setEmail] = useState("");
    const [password, setPassword] = useState("");
    const [totp, setTotp] = useState("");
    const [needsTotp, setNeedsTotp] = useState(false);
    const [fields, setFields] = useState<FieldErrors<LoginField>>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    function fieldError(field: LoginField): string | undefined {
        const key = fields[field];
        return key === undefined ? undefined : translate(key);
    }

    async function submit(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (sending) return;
        const local: FieldErrors<LoginField> = {};
        if (!validEmail(email)) local.email = "login.emailInvalid";
        if (password === "") local.password = "login.emptyPassword";
        if (needsTotp && totp.trim() === "") local.totp = "login.totpRequired";
        const invalid = firstInvalid<LoginField>(["email", "password", "totp"], local);
        setBanner(null);
        setFields(local);
        if (invalid !== null) {
            focusField(FIELD_IDS[invalid]);
            return;
        }
        setSending(true);
        try {
            const session = await signInWithPassword(email, password, needsTotp ? totp : undefined);
            clearExpiryNotice();
            navigate(resolveDefaultOrgPath(session.orgs), { replace: true });
        } catch (error) {
            const outcome = loginFailure(error, needsTotp && totp.trim() !== "");
            setNeedsTotp(outcome.needsTotp);
            setFields(outcome.fields);
            setBanner(outcome.banner === null ? null : translate(outcome.banner));
            const target = firstInvalid<LoginField>(["email", "password", "totp"], outcome.fields);
            if (target !== null) focusField(FIELD_IDS[target]);
            else if (outcome.needsTotp) focusField(FIELD_IDS.totp);
        } finally {
            setSending(false);
        }
    }

    const notice = expired ? translate("login.expiredBody") : null;

    return (
        <AccountLayout pitch="login">
            <AuthCard titleId="poph-auth-title">
                <AuthCardHead
                    titleId="poph-auth-title"
                    eyebrow={translate("login.accountEyebrow")}
                    title={translate("login.accountTitle")}
                    shortTitle={translate("login.accountTitleShort")}
                    subtitle={translate("login.accountSubtitle")}
                />
                {notice !== null && banner === null && <FormAlert tone="warn" message={notice} />}
                <FormAlert message={banner} />
                <form className="poph-auth__form" onSubmit={submit} noValidate>
                    <div className="poph-auth__fields">
                        <SofaField
                            label={translate("login.emailLabel")}
                            htmlFor={FIELD_IDS.email}
                            error={fieldError("email")}
                        >
                            {(control) => (
                                <SofaInput
                                    {...controlProps(control)}
                                    type="email"
                                    inputMode="email"
                                    value={email}
                                    autoComplete="username"
                                    autoFocus
                                    spellCheck={false}
                                    placeholder={translate("login.accountEmailPlaceholder")}
                                    onChange={(event) => setEmail(event.target.value)}
                                />
                            )}
                        </SofaField>
                        <div className="poph-auth__password">
                            <SofaField
                                label={translate("login.passwordLabel")}
                                htmlFor={FIELD_IDS.password}
                                error={fieldError("password")}
                            >
                                {(control) => (
                                    <SecretInput
                                        control={control}
                                        value={password}
                                        onChange={setPassword}
                                        autoComplete="current-password"
                                        placeholder={translate("login.accountPasswordPlaceholder")}
                                        showLabel={translate("login.showPassword")}
                                        hideLabel={translate("login.hidePassword")}
                                    />
                                )}
                            </SofaField>
                            <Link className="poph-auth__field-action" to="/password/forgot">
                                {translate("login.forgotLink")}
                            </Link>
                        </div>
                        {needsTotp && (
                            <SofaField
                                label={translate("login.totpLabel")}
                                hint={translate("login.totpHint")}
                                htmlFor={FIELD_IDS.totp}
                                error={fieldError("totp")}
                            >
                                {(control) => (
                                    <SofaInput
                                        {...controlProps(control)}
                                        value={totp}
                                        inputMode="numeric"
                                        autoComplete="one-time-code"
                                        maxLength={10}
                                        onChange={(event) => setTotp(event.target.value)}
                                    />
                                )}
                            </SofaField>
                        )}
                    </div>
                    <SofaButton
                        type="submit"
                        variant="primary"
                        fullWidth
                        loading={sending}
                        className="poph-auth__submit"
                    >
                        {translate("login.accountSubmit")}
                    </SofaButton>
                </form>
                <p className="poph-auth__switch">
                    <span>{translate("login.noAccount")} </span>
                    <Link className="poph-auth__switch-link" to={signupPathFromSearch(searchParams)}>
                        {translate("login.createAccount")}
                    </Link>
                </p>
            </AuthCard>
        </AccountLayout>
    );
}
