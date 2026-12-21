import { createElement, Fragment, useEffect, type ReactNode } from "react";
import { usePathname, useRouter } from "expo-router";
import { Text, View } from "react-native";
import type { Org } from "@console/api/client";
import { useI18n } from "../i18n";
import { resolveOrgLanding } from "./orgs";
import { useSession, type SessionMode } from "./SessionProvider";

export type GuardInput = {
    mode: SessionMode;
    booting: boolean;
    authenticated: boolean;
    pathname: string;
    orgs: readonly Org[];
    lastOrgId: string | null;
};

export type GuardDecision =
    | { kind: "loading" }
    | { kind: "unsupported" }
    | { kind: "redirect"; href: string }
    | { kind: "allow" };

export function isPublicAuthPath(pathname: string): boolean {
    const clean = pathname.replace(/\/+$/, "") || "/";
    return clean === "/login" || clean === "/signup" || clean.startsWith("/password/");
}

export function guardDecision(input: GuardInput): GuardDecision {
    if (input.booting) return { kind: "loading" };
    if (input.mode === "unsupported") return { kind: "unsupported" };
    const publicPath = isPublicAuthPath(input.pathname);
    if (!input.authenticated) {
        if (publicPath) return { kind: "allow" };
        return { kind: "redirect", href: "/login" };
    }
    if (publicPath || input.pathname === "" || input.pathname === "/") {
        return { kind: "redirect", href: resolveOrgLanding(input.orgs, input.lastOrgId) };
    }
    return { kind: "allow" };
}

export function UnsupportedModeScreen(): ReactNode {
    const { translate } = useI18n();
    return createElement(
        View,
        { testID: "unsupported-mode" },
        createElement(Text, null, translate("auth.unsupportedModeTitle")),
        createElement(Text, null, translate("auth.unsupportedModeBody")),
    );
}

export function RouteGuard({ children }: { children: ReactNode }): ReactNode {
    const { session, booting, mode, lastOrgId } = useSession();
    const pathname = usePathname();
    const router = useRouter();
    const decision = guardDecision({
        mode,
        booting,
        authenticated: session !== null,
        pathname,
        orgs: session?.orgs ?? [],
        lastOrgId,
    });
    const redirectHref = decision.kind === "redirect" ? decision.href : null;
    useEffect(() => {
        if (redirectHref !== null) router.replace(redirectHref);
    }, [redirectHref, router]);
    if (decision.kind === "loading") return null;
    if (decision.kind === "unsupported") return createElement(UnsupportedModeScreen);
    return createElement(Fragment, null, children);
}
