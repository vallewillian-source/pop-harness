import { login as ptBRLogin } from "../pt-BR/login";

export const login: Record<keyof typeof ptBRLogin, string> = {
    title: "POP Harness Console",
    subtitle: "Access with e-mail and password or with a token. Internal use.",
    expiredTitle: "Session ended",
    expiredBody: "This session is no longer accepted by the instance.",
    offlineTitle: "Offline",
    invalidCredentials: "Incorrect e-mail or password.",
    forbidden: "Your account has no access to this instance. Check with the operations team.",
    invalidToken:
        "Invalid or revoked token. Check with the operations team or generate another one with `poph token`.",
    unreachableInstance:
        "Could not reach the instance at {origin}. Verify that the `poph serve` process is running.",
    unexpectedError: "Unexpected sign-in failure. Please try again.",
    externalLoginAction: "Continue in the external login",
    externalLoginFailed:
        "The external login did not return a valid session. Sign in again.",
    emailLabel: "E-mail",
    emailPlaceholder: "you@company.com",
    passwordLabel: "Password",
    passwordPlaceholder: "Your password",
    showPassword: "Show password",
    hidePassword: "Hide password",
    humanSessionNotice:
        "The access token stays only in memory in this tab; the session is renewed by the refresh cookie while it is valid.",
    roleNotice: "What the Console shows follows your role: read, write or administration.",
    useToken: "Sign in with an access token",
    usePassword: "Sign in with e-mail and password",
    tokenLabel: "Access token",
    tokenHint:
        "Administrative token generated with `poph token` on the instance or set in [admin].global_tokens, or the external identity token issued by the instance.",
    tokenPlaceholder: "pophg_…, poph_… or external identity token",
    showToken: "Show token",
    hideToken: "Hide token",
    instanceLabel: "Instance",
    submit: "Sign in to Console",
    sessionNotice:
        "The token stays only in this tab's memory and browser session storage: closing the tab ends access. Nothing is stored permanently.",
    scopeNotice:
        "Scope is defined by the token: global sees all organizations, organization sees only its own. An external identity token follows the organizations returned by the instance.",
    emptyToken: "enter the access token",
    emptyEmail: "enter the e-mail",
    emptyPassword: "enter the password",
};
