import { useState, type FormEvent } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconEye,
    IconEyeOff,
    IconKey,
    SofaBanner,
    SofaButton,
    SofaField,
    SofaIconButton,
    SofaInput,
    SofaStatusIndicator,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../api/client";
import { LanguageSwitcher } from "../components/LanguageSwitcher";
import { useI18n } from "../i18n";
import { externalLoginAddress } from "../session/externalLogin";
import { resolveDefaultOrgPath, useSession } from "../session/Session";
import { useUiConfig } from "../ui/UiConfigProvider";
import "../styles/login.css";

function instance(): string {
    return window.location.origin;
}

type Mode = "password" | "token";

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function Login() {
    const { translate } = useI18n();
    const {
        "signIn": signIn,
        signInWithPassword,
        expired,
        clearExpiryNotice,
        externalLoginFailed,
    } = useSession();
    const config = useUiConfig();
    const location = useLocation();
    const navigate = useNavigate();
    const externalLogin = externalLoginAddress(
        config,
        window.location.origin,
        location.pathname,
        location.search,
    );
    const [mode, setMode] = useState<Mode>("password");
    const [email, setEmail] = useState("");
    const [password, setPassword] = useState("");
    const [token, setToken] = useState("");
    const [visible, setVisible] = useState(false);
    const [errorField, setErrorField] = useState<string | null>(null);
    const [networkError, setNetworkError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    function clearErrors(): void {
        setErrorField(null);
        setNetworkError(null);
    }

    function failure(error: unknown): void {
        if (error instanceof ApiError) {
            if (error.noServer) {
                setNetworkError(
                    translate("login.unreachableInstance", { origin: instance() }),
                );
                return;
            }
            if (error.unauthorized) {
                setErrorField(
                    translate(
                        mode === "password"
                            ? "login.invalidCredentials"
                            : "login.invalidToken",
                    ),
                );
                return;
            }
            if (error.forbidden) {
                setErrorField(translate("login.forbidden"));
                return;
            }
            setErrorField(error.message);
            return;
        }
        setNetworkError(translate("login.unexpectedError"));
    }

    async function enter(tokenValue: string): Promise<void> {
        const session = await signIn(tokenValue);
        clearExpiryNotice();
        navigate(resolveDefaultOrgPath(session.orgs), { replace: true });
    }

    async function sendPassword(event: FormEvent): Promise<void> {
        event.preventDefault();
        clearErrors();
        setSending(true);
        try {
            const session = await signInWithPassword(email, password);
            clearExpiryNotice();
            navigate(resolveDefaultOrgPath(session.orgs), { replace: true });
        } catch (error) {
            failure(error);
        } finally {
            setSending(false);
        }
    }

    async function sendToken(event: FormEvent): Promise<void> {
        event.preventDefault();
        clearErrors();
        setSending(true);
        try {
            await enter(token);
        } catch (error) {
            failure(error);
        } finally {
            setSending(false);
        }
    }

    function changeMode(next: Mode): void {
        clearErrors();
        setVisible(false);
        setMode(next);
    }

    function openExternalLogin(): void {
        if (externalLogin !== null) window.location.assign(externalLogin);
    }

    return (
        <main className="poph-login" role="main">
            <section className="poph-login__block" aria-labelledby="poph-login-titulo">
                <div className="poph-login__top">
                    <div className="poph-login__mark">
                        <span className="poph-login__monogram" aria-hidden="true">
                            P
                        </span>
                        <span className="poph-login__name">POP HARNESS</span>
                    </div>
                    <LanguageSwitcher />
                </div>
                <h1 id="poph-login-titulo" className="poph-login__title">
                    {translate("login.title")}
                </h1>
                <p className="poph-login__description">{translate("login.subtitle")}</p>

                {(expired || networkError || externalLoginFailed) && (
                    <div className="poph-login__notices">
                        {expired && (
                            <SofaBanner tone="warn" title={translate("login.expiredTitle")}>
                                {translate("login.expiredBody")}
                            </SofaBanner>
                        )}
                        {externalLoginFailed && (
                            <SofaBanner tone="danger">
                                {translate("login.externalLoginFailed")}
                            </SofaBanner>
                        )}
                        {networkError && (
                            <SofaBanner tone="danger" title={translate("login.offlineTitle")}>
                                {networkError}
                            </SofaBanner>
                        )}
                    </div>
                )}

                {externalLogin !== null && (
                    <SofaButton
                        type="button"
                        variant="secondary"
                        fullWidth
                        onClick={openExternalLogin}
                    >
                        {translate("login.externalLoginAction")}
                    </SofaButton>
                )}

                {mode === "password" ? (
                    <form className="poph-login__form" onSubmit={sendPassword} noValidate>
                        <SofaField
                            label={translate("login.emailLabel")}
                            htmlFor="poph-email"
                            required
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    id="poph-email"
                                    type="email"
                                    value={email}
                                    autoComplete="username"
                                    autoFocus
                                    spellCheck={false}
                                    placeholder={translate("login.emailPlaceholder")}
                                    onChange={(event) => setEmail(event.target.value)}
                                />
                            )}
                        </SofaField>

                        <SofaField
                            label={translate("login.passwordLabel")}
                            error={errorField ?? undefined}
                            htmlFor="poph-password"
                            required
                        >
                            {(control) => (
                                <div className="poph-login__field">
                                    <SofaInput
                                        {...withoutDescribedBy(control)}
                                        id="poph-password"
                                        type={visible ? "text" : "password"}
                                        value={password}
                                        autoComplete="current-password"
                                        placeholder={translate("login.passwordPlaceholder")}
                                        onChange={(event) => setPassword(event.target.value)}
                                    />
                                    <SofaIconButton
                                        label={
                                            visible
                                                ? translate("login.hidePassword")
                                                : translate("login.showPassword")
                                        }
                                        size={36}
                                        type="button"
                                        onClick={() => setVisible((current) => !current)}
                                    >
                                        {visible ? (
                                            <IconEyeOff aria-hidden="true" />
                                        ) : (
                                            <IconEye aria-hidden="true" />
                                        )}
                                    </SofaIconButton>
                                </div>
                            )}
                        </SofaField>

                        <div className="poph-fact">
                            <span className="poph-fact__label">
                                {translate("login.instanceLabel")}
                            </span>
                            <span className="poph-fact__value poph-fact__value--mono">
                                {instance()}
                            </span>
                        </div>

                        <SofaButton
                            type="submit"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            icon={<IconKey aria-hidden="true" />}
                        >
                            {translate("login.submit")}
                        </SofaButton>

                        <p className="poph-login__notice">{translate("login.humanSessionNotice")}</p>

                        <SofaStatusIndicator tone="muted">
                            {translate("login.roleNotice")}
                        </SofaStatusIndicator>

                        <button
                            type="button"
                            className="poph-login__switch"
                            onClick={() => changeMode("token")}
                        >
                            {translate("login.useToken")}
                        </button>
                    </form>
                ) : (
                    <form className="poph-login__form" onSubmit={sendToken} noValidate>
                        <SofaField
                            label={translate("login.tokenLabel")}
                            hint={translate("login.tokenHint")}
                            error={errorField ?? undefined}
                            required
                            htmlFor="poph-token"
                        >
                            {(control) => (
                                <div className="poph-login__field">
                                    <SofaInput
                                        {...withoutDescribedBy(control)}
                                        id="poph-token"
                                        type={visible ? "text" : "password"}
                                        value={token}
                                        autoComplete="off"
                                        autoFocus
                                        spellCheck={false}
                                        placeholder={translate("login.tokenPlaceholder")}
                                        onChange={(event) => setToken(event.target.value)}
                                    />
                                    <SofaIconButton
                                        label={
                                            visible
                                                ? translate("login.hideToken")
                                                : translate("login.showToken")
                                        }
                                        size={36}
                                        type="button"
                                        onClick={() => setVisible((current) => !current)}
                                    >
                                        {visible ? (
                                            <IconEyeOff aria-hidden="true" />
                                        ) : (
                                            <IconEye aria-hidden="true" />
                                        )}
                                    </SofaIconButton>
                                </div>
                            )}
                        </SofaField>

                        <div className="poph-fact">
                            <span className="poph-fact__label">
                                {translate("login.instanceLabel")}
                            </span>
                            <span className="poph-fact__value poph-fact__value--mono">
                                {instance()}
                            </span>
                        </div>

                        <SofaButton
                            type="submit"
                            variant="primary"
                            fullWidth
                            loading={sending}
                            icon={<IconKey aria-hidden="true" />}
                        >
                            {translate("login.submit")}
                        </SofaButton>

                        <p className="poph-login__notice">{translate("login.sessionNotice")}</p>

                        <SofaStatusIndicator tone="muted">
                            {translate("login.scopeNotice")}
                        </SofaStatusIndicator>

                        <button
                            type="button"
                            className="poph-login__switch"
                            onClick={() => changeMode("password")}
                        >
                            {translate("login.usePassword")}
                        </button>
                    </form>
                )}
            </section>
        </main>
    );
}
