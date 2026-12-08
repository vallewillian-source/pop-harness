import type { TranslationKey } from "../i18n/catalog";
import type { AuthMode, UiConfig } from "../ui/config";

export type LoginMode = "account" | "token";

type LoginSignals = Pick<UiConfig, "auth_mode" | "pop_auth">;

export function usesExternalIdentity(authMode: AuthMode): boolean {
    return authMode === "external" || authMode === "token+external";
}

/**
 * The account screens (login, sign-up and password recovery) talk to the pop-auth
 * HTTP API, which only the POP Atende integration provides. `[auth].pop_auth` is the
 * explicit signal of that integration: without it, an installation with any other
 * issuer keeps the `[ui].login_url` handoff and the installation token screen, even
 * in `external` and `token+external`.
 */
export function loginMode(config: LoginSignals): LoginMode {
    return config.pop_auth && usesExternalIdentity(config.auth_mode) ? "account" : "token";
}

/**
 * The installation token screen is for every installation that is not the POP Atende
 * account mode: the standalone Harness, and a generic external provider, where the
 * Console keeps the legacy handoff and the token form.
 */
export function showsTokenScreen(config: LoginSignals): boolean {
    return loginMode(config) === "token";
}

/**
 * The placeholder of the token field names only what the server accepts in this mode:
 * installation tokens in `token`, the issuer token in `external`, both in
 * `token+external`. A pure token installation never mentions an identity token.
 */
export function tokenPlaceholderKey(authMode: AuthMode): TranslationKey {
    if (authMode === "token") return "login.tokenPlaceholderInstall";
    if (authMode === "external") return "login.tokenPlaceholderExternal";
    return "login.tokenPlaceholder";
}
