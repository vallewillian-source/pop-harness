import type { TranslationKey } from "../i18n/catalog";
import type { AuthMode, UiConfig } from "../ui/config";

export type LoginMode = "account" | "token";

type LoginSignals = Pick<UiConfig, "auth_mode" | "pop_auth">;

export function usesExternalIdentity(authMode: AuthMode): boolean {
    return authMode === "external" || authMode === "token+external";
}

export function loginMode(config: LoginSignals): LoginMode {
    return config.pop_auth && usesExternalIdentity(config.auth_mode) ? "account" : "token";
}

export function showsTokenScreen(config: LoginSignals): boolean {
    return loginMode(config) === "token";
}

export function tokenPlaceholderKey(authMode: AuthMode): TranslationKey {
    if (authMode === "token") return "login.tokenPlaceholderInstall";
    if (authMode === "external") return "login.tokenPlaceholderExternal";
    return "login.tokenPlaceholder";
}
