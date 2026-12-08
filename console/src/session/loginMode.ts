import type { AuthMode } from "../ui/config";

export type LoginMode = "account" | "token";

export function loginMode(authMode: AuthMode): LoginMode {
    return authMode === "external" || authMode === "token+external" ? "account" : "token";
}
