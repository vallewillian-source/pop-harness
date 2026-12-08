import type { AuthMode } from "../ui/config";

export type LoginMode = "account" | "token";

export function loginMode(authMode: AuthMode): LoginMode {
    return authMode === "external" || authMode === "token+external" ? "account" : "token";
}

/**
 * The installation token screen belongs to the standalone Harness. In the account
 * modes (`external` and `token+external`) the Console signs in against pop-auth;
 * a global token still works on the API and for machine integrations, but the
 * Console does not offer a token form.
 */
export function showsTokenScreen(authMode: AuthMode): boolean {
    return authMode === "token";
}
