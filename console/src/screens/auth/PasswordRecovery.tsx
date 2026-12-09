import { useState, type FormEvent } from "react";
import { Link, useLocation } from "react-router-dom";
import { SofaBanner, SofaButton, SofaField, SofaInput } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { requestPasswordReset, resetPassword } from "../../session/human";
import {
    AccountLayout,
    AuthCard,
    AuthCardHead,
    FormAlert,
    SecretInput,
    controlProps,
    focusField,
    hintMore,
} from "./AuthLayout";
import { passwordFits, readResetToken, validEmail } from "./authForm";

function recoveryBanner(error: unknown): TranslationKey {
    if (!(error instanceof ApiError)) return "login.unexpectedError";
    if (error.noServer) return "login.networkFailure";
    if (error.status === 429) return "login.rateLimited";
    if (error.status === 400) return "login.resetInvalid";
    return "login.unexpectedError";
}

export function PasswordForgot() {
    const { translate } = useI18n();
    const [email, setEmail] = useState("");
    const [error, setError] = useState<string | undefined>(undefined);
    const [banner, setBanner] = useState<string | null>(null);
    const [sentTo, setSentTo] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    async function submit(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (sending) return;
        setBanner(null);
        if (!validEmail(email)) {
            setError(translate("login.emailInvalid"));
            focusField("poph-forgot-email");
            return;
        }
        setError(undefined);
        setSending(true);
        try {
            await requestPasswordReset(email.trim());
            setSentTo(email.trim());
        } catch (failure) {
            const key = recoveryBanner(failure);
            setBanner(translate(key === "login.resetInvalid" ? "login.emailInvalid" : key));
        } finally {
            setSending(false);
        }
    }

    return (
        <AccountLayout pitch="login">
            <AuthCard titleId="poph-forgot-title">
                <AuthCardHead
                    titleId="poph-forgot-title"
                    eyebrow={translate("login.forgotEyebrow")}
                    title={translate(sentTo === null ? "login.forgotTitle" : "login.forgotSentTitle")}
                    subtitle={
                        sentTo === null
                            ? translate("login.forgotSubtitle")
                            : translate("login.forgotSentBody", { email: sentTo })
                    }
                />
                {sentTo === null && (
                    <>
                        <FormAlert message={banner} />
                        <form className="poph-auth__form" onSubmit={submit} noValidate>
                            <div className="poph-auth__fields">
                                <SofaField
                                    label={translate("login.emailLabel")}
                                    htmlFor="poph-forgot-email"
                                    error={error}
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
                            </div>
                            <SofaButton
                                type="submit"
                                variant="primary"
                                fullWidth
                                loading={sending}
                                className="poph-auth__submit"
                            >
                                {translate("login.forgotSubmit")}
                            </SofaButton>
                        </form>
                    </>
                )}
                <p className="poph-auth__switch">
                    <Link to="/login">{translate("login.backToLogin")}</Link>
                </p>
            </AuthCard>
        </AccountLayout>
    );
}

export function PasswordReset() {
    const { translate } = useI18n();
    const { search } = useLocation();
    const token = readResetToken(search);
    const [password, setPassword] = useState("");
    const [confirm, setConfirm] = useState("");
    const [errors, setErrors] = useState<{ password?: string; confirm?: string }>({});
    const [banner, setBanner] = useState<string | null>(null);
    const [expiredLink, setExpiredLink] = useState(false);
    const [done, setDone] = useState(false);
    const [sending, setSending] = useState(false);

    async function submit(event: FormEvent): Promise<void> {
        event.preventDefault();
        if (sending || token === null) return;
        setBanner(null);
        const next: { password?: string; confirm?: string } = {};
        if (!passwordFits(password)) next.password = translate("login.passwordLength");
        if (confirm === "") next.confirm = translate("login.confirmRequired");
        else if (confirm !== password) next.confirm = translate("login.confirmMismatch");
        setErrors(next);
        if (next.password !== undefined) return focusField("poph-reset-password");
        if (next.confirm !== undefined) return focusField("poph-reset-confirm");
        setSending(true);
        try {
            await resetPassword(token, password);
            setDone(true);
        } catch (failure) {
            const key = recoveryBanner(failure);
            setExpiredLink(key === "login.resetInvalid");
            setBanner(translate(key));
        } finally {
            setSending(false);
        }
    }

    const head = done
        ? { title: "login.resetDoneTitle", subtitle: "login.resetDoneBody" }
        : { title: "login.resetTitle", subtitle: "login.resetSubtitle" };

    return (
        <AccountLayout pitch="login">
            <AuthCard titleId="poph-reset-title">
                <AuthCardHead
                    titleId="poph-reset-title"
                    eyebrow={translate("login.resetEyebrow")}
                    title={translate(head.title as TranslationKey)}
                    subtitle={translate(head.subtitle as TranslationKey)}
                />
                {token === null && !done && (
                    <div role="alert">
                        <SofaBanner tone="warn">{translate("login.resetMissing")}</SofaBanner>
                    </div>
                )}
                {token !== null && !done && (
                    <>
                        <FormAlert message={banner} />
                        <form className="poph-auth__form" onSubmit={submit} noValidate>
                            <div className="poph-auth__fields">
                                <div className="poph-auth__hint-more" style={hintMore(translate("login.passwordHintMore"))}>
                                    <SofaField
                                        label={translate("login.newPasswordLabel")}
                                        hint={translate("login.passwordHint")}
                                        htmlFor="poph-reset-password"
                                        error={errors.password}
                                    >
                                        {(control) => (
                                            <SecretInput
                                                control={control}
                                                value={password}
                                                onChange={setPassword}
                                                autoComplete="new-password"
                                                autoFocus
                                                placeholder={translate("login.signupPasswordPlaceholder")}
                                                showLabel={translate("login.showPassword")}
                                                hideLabel={translate("login.hidePassword")}
                                            />
                                        )}
                                    </SofaField>
                                </div>
                                <SofaField
                                    label={translate("login.confirmLabel")}
                                    htmlFor="poph-reset-confirm"
                                    error={errors.confirm}
                                >
                                    {(control) => (
                                        <SecretInput
                                            control={control}
                                            value={confirm}
                                            onChange={setConfirm}
                                            autoComplete="new-password"
                                            placeholder={translate("login.confirmPlaceholder")}
                                            showLabel={translate("login.showConfirm")}
                                            hideLabel={translate("login.hideConfirm")}
                                        />
                                    )}
                                </SofaField>
                            </div>
                            <SofaButton
                                type="submit"
                                variant="primary"
                                fullWidth
                                loading={sending}
                                className="poph-auth__submit"
                            >
                                {translate("login.resetSubmit")}
                            </SofaButton>
                        </form>
                    </>
                )}
                <p className="poph-auth__switch">
                    {(token === null || expiredLink) && !done ? (
                        <Link to="/password/forgot">{translate("login.requestNewLink")}</Link>
                    ) : (
                        <Link to="/login">{translate("login.backToLogin")}</Link>
                    )}
                </p>
            </AuthCard>
        </AccountLayout>
    );
}
