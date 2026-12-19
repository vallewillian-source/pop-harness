import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import {
    ApiError,
    getToken,
    request,
    setRefreshHandler,
    setToken,
    whenExpired,
    type OrgList,
    type Org,
} from "../api/client";
import { clearAvatarCache } from "../api/avatars";
import { translate } from "../i18n";
import {
    canAdmin as levelCanAdmin,
    canWrite as levelCanWrite,
    isAccessLevel,
    isSessionRole,
    levelForRole,
    type AccessLevel,
    type SessionRole,
} from "./access";
import {
    loginWithPassword,
    logoutHumanSession,
    refreshHumanSession,
    signupWithPassword,
    switchOrg,
    waitForPendingRefresh,
    type HumanAuth,
    type SignupPayload,
    type HumanUser,
} from "./human";
import {
    OrgSwitchError,
    activeRole,
    buildMemberships,
    clearActiveTenant,
    clearOrgNotice,
    decodeTokenOrgId,
    findActiveOrg,
    navigateToOrgHome,
    orgHomePath,
    readActiveTenant,
    writeActiveTenant,
    writeOrgNotice,
    type Membership,
    type OrgNoticeReason,
} from "./organization";
import { eraseFragment, readFragmentToken } from "./externalLogin";
import { useUiConfig, useUiConfigReady } from "../ui/UiConfigProvider";
import { removePushSubscriptionForSignOut } from "../notifications/registration";

const KEY = "poph-console.sessao";

export type Scope = "global" | "org";

export type SessionKind = "token" | "human";

export type Session = {
    token: string;
    scope: Scope;
    orgs: Org[];
    kind: SessionKind;
    role: SessionRole | null;
    level: AccessLevel;
    user: HumanUser | null;
};

type Context = {
    session: Session | null;
    "expired": boolean;
    "booting": boolean;
    "role": SessionRole | null;
    "level": AccessLevel;
    "canWrite": boolean;
    "canAdmin": boolean;
    "externalLoginFailed": boolean;
    "memberships": Membership[];
    "switching": boolean;
    "switchOrganization": (tenantId: string) => Promise<void>;
    "refreshForTab": () => Promise<string | null>;
    "signIn": (token: string) => Promise<Session>;
    "signInWithPassword": (
        email: string,
        password: string,
        totpCode?: string,
    ) => Promise<Session>;
    "signUp": (payload: SignupPayload) => Promise<Session>;
    "adoptHumanSession": (auth: HumanAuth) => Promise<Session>;
    "signOut": () => void;
    "reloadOrgs": () => Promise<void>;
    "clearExpiryNotice": () => void;
};

const SessionContext = createContext<Context | null>(null);

function tokenScope(token: string, orgs: Org[]): Scope {
    if (token.startsWith("pophg_")) return "global";
    if (token.startsWith("poph_")) return "org";
    return orgs.length > 1 ? "global" : "org";
}

function humanRole(auth: HumanAuth, orgs: Org[]): SessionRole | null {
    return activeRole(auth.user, orgs, decodeTokenOrgId(auth.access_token));
}

function tokenSession(token: string, orgs: Org[]): Session {
    return {
        token,
        scope: tokenScope(token, orgs),
        orgs,
        kind: "token",
        role: null,
        level: "admin",
        user: null,
    };
}

function humanSession(auth: HumanAuth, orgs: Org[]): Session {
    const role = humanRole(auth, orgs);
    return {
        token: auth.access_token,
        scope: tokenScope(auth.access_token, orgs),
        orgs,
        kind: "human",
        role,
        level: levelForRole(role),
        user: auth.user,
    };
}

function readUser(value: unknown): HumanUser | null {
    if (value === null || typeof value !== "object") return null;
    const candidate = value as Partial<HumanUser>;
    if (typeof candidate.id !== "string" || !Array.isArray(candidate.organizations)) return null;
    return {
        id: candidate.id,
        email: typeof candidate.email === "string" ? candidate.email : "",
        display_name: typeof candidate.display_name === "string" ? candidate.display_name : "",
        organizations: candidate.organizations.filter(
            (item): item is HumanUser["organizations"][number] =>
                item !== null &&
                typeof item === "object" &&
                typeof item.org_id === "string" &&
                Array.isArray(item.roles),
        ),
    };
}

function readFromTab(): Session | null {
    try {
        const text = window.sessionStorage.getItem(KEY);
        if (!text) return null;
        const loaded = JSON.parse(text) as Partial<Session>;
        if (!Array.isArray(loaded.orgs)) return null;
        const kind: SessionKind = loaded.kind === "human" ? "human" : "token";
        if (kind === "token" && typeof loaded.token !== "string") return null;
        const role = isSessionRole(loaded.role) ? loaded.role : null;
        return {
            token: typeof loaded.token === "string" ? loaded.token : "",
            scope: loaded["scope"] === "org" ? "org" : "global",
            orgs: loaded.orgs as Org[],
            kind,
            role,
            level: isAccessLevel(loaded.level) ? loaded.level : levelForRole(role),
            user: readUser(loaded.user),
        };
    } catch {
        return null;
    }
}

function saveToTab(session: Session | null): void {
    try {
        if (session) {
            const stored =
                session.kind === "human"
                    ? {
                          scope: session.scope,
                          orgs: session.orgs,
                          kind: session.kind,
                          role: session.role,
                          level: session.level,
                          user: session.user,
                      }
                    : session;
            window.sessionStorage.setItem(KEY, JSON.stringify(stored));
        } else {
            window.sessionStorage.removeItem(KEY);
        }
    } catch {
    }
}

async function loadOrgs(closeSession = false): Promise<Org[]> {
    const list = await request<OrgList>(
        "/admin/v1/orgs?limit=200",
        {},
        { "closeSession": closeSession },
    );
    return list.items;
}

async function loadOrgsWithToken(token: string): Promise<Org[]> {
    let response: Response;
    try {
        response = await fetch("/admin/v1/orgs?limit=200", {
            headers: { accept: "application/json", authorization: `Bearer ${token}` },
        });
    } catch (error) {
        const reason = error instanceof Error ? error.message : String(error);
        throw new ApiError(0, "network", translate("client.networkError", { reason }));
    }
    const text = await response.text();
    let body: unknown;
    if (text !== "") {
        try {
            body = JSON.parse(text) as unknown;
        } catch {
            body = undefined;
        }
    }
    if (!response.ok) {
        const payload = body as { code?: unknown; message?: unknown } | undefined;
        const code = typeof payload?.code === "string" ? payload.code : `http_${response.status}`;
        const message =
            typeof payload?.message === "string" && payload.message !== ""
                ? payload.message
                : translate("client.httpError", { status: response.status });
        throw new ApiError(response.status, code, message);
    }
    const list = body as OrgList | undefined;
    return Array.isArray(list?.items) ? list.items : [];
}

type RefreshStep = {
    auth: HumanAuth;
    "navigated": boolean;
};

const NEVER: Promise<void> = new Promise<void>(() => undefined);

export const LAST_ORG_STORAGE_KEY = "poph-console.lastOrgId";

function readLastOrgId(): string | null {
    try {
        return window.localStorage.getItem(LAST_ORG_STORAGE_KEY);
    } catch {
        return null;
    }
}

export function writeLastOrgId(orgId: string): void {
    try {
        window.localStorage.setItem(LAST_ORG_STORAGE_KEY, orgId);
    } catch {
        return;
    }
}

function orgIdFromRoute(current: Session): string | null {
    const location = globalThis.location as { pathname?: unknown } | undefined;
    const pathname = typeof location?.pathname === "string" ? location.pathname : "";
    const segments = pathname.split("/").filter(Boolean);
    if (segments[0] !== "orgs" || segments[1] === undefined) return null;
    let candidate = segments[1];
    try {
        candidate = decodeURIComponent(candidate);
    } catch {
        candidate = segments[1];
    }
    const matched = current.orgs.find(
        (org) => org.id === candidate || org.external_tenant_id === candidate,
    );
    return matched?.id ?? null;
}

function signOutOrgId(current: Session): string | null {
    const route = orgIdFromRoute(current);
    if (route !== null) return route;
    const tenant = readActiveTenant();
    if (tenant !== null) {
        const active = findActiveOrg(current.orgs, tenant);
        if (active !== undefined) return active.id;
    }
    const tokenOrg = decodeTokenOrgId(current.token);
    if (tokenOrg !== null) {
        const active = findActiveOrg(current.orgs, tokenOrg);
        if (active !== undefined) return active.id;
    }
    if (current.orgs.length === 1) return current.orgs[0]?.id ?? null;
    return null;
}

export function resolveDefaultOrgPath(orgs: Org[]): string {
    const saved = readLastOrgId();
    if (saved !== null && orgs.some((org) => org.id === saved)) return `/orgs/${saved}`;
    const first = orgs[0];
    return first ? `/orgs/${first.id}` : "/orgs";
}

export function SessionProvider({ children }: { children: ReactNode }) {
    const initial = useMemo(readFromTab, []);
    const [session, setSession] = useState<Session | null>(() => {
        if (initial !== null && initial.kind === "token") {
            setToken(initial.token);
            return initial;
        }
        setToken(null);
        return null;
    });
    const [booting, setBooting] = useState(true);
    const [expired, setExpired] = useState(false);
    const [externalLoginFailed, setExternalLoginFailed] = useState(false);
    const config = useUiConfig();
    const configReady = useUiConfigReady();
    const sessionRef = useRef<Session | null>(session);
    const alive = useRef(true);
    const booted = useRef(false);
    const [switching, setSwitching] = useState(false);
    const switchingRef = useRef(false);
    const renewRef = useRef<Promise<string | null> | null>(null);
    const navigationPendingRef = useRef(false);
    const signOutCleanupRef = useRef<Promise<void> | null>(null);
    const sessionGenerationRef = useRef(0);

    useEffect(() => {
        sessionRef.current = session;
    }, [session]);

    const signOut = useCallback(() => {
        const current = sessionRef.current;
        if (current === null && signOutCleanupRef.current !== null) return;
        const token = getToken();
        const human = current !== null && current.kind === "human";
        const orgId = current === null ? null : signOutOrgId(current);
        sessionGenerationRef.current += 1;
        const generation = sessionGenerationRef.current;
        clearAvatarCache();
        saveToTab(null);
        clearActiveTenant();
        clearOrgNotice();
        navigationPendingRef.current = false;
        sessionRef.current = null;
        setSession(null);
        const removal =
            orgId !== null && token !== null
                ? removePushSubscriptionForSignOut(orgId, { token })
                : Promise.resolve(false);
        const cleanup = removal
            .catch(() => false)
            .then(() => {
                if (sessionGenerationRef.current !== generation) return;
                if (human && token !== null) void logoutHumanSession(token);
                if (getToken() === token) setToken(null);
            });
        signOutCleanupRef.current = cleanup;
        void cleanup.finally(() => {
            if (signOutCleanupRef.current === cleanup) signOutCleanupRef.current = null;
        });
    }, []);

    useEffect(() => {
        whenExpired(() => {
            if (navigationPendingRef.current) return;
            setExpired(true);
            signOut();
        });
        return () => whenExpired(null);
    }, [signOut]);

    const adoptTokenOrg = useCallback(
        async (auth: HumanAuth, tokenOrg: string, reason: OrgNoticeReason): Promise<RefreshStep> => {
            navigationPendingRef.current = true;
            writeActiveTenant(tokenOrg);
            writeOrgNotice(reason);
            clearAvatarCache();
            let target = "/";
            try {
                const orgs = await loadOrgsWithToken(auth.access_token);
                const org = findActiveOrg(orgs, tokenOrg);
                if (org !== undefined) target = orgHomePath(org.id);
            } catch {
                target = "/";
            }
            window.location.assign(target);
            return { auth, "navigated": true };
        },
        [],
    );

    const refreshForTabStep = useCallback(async (): Promise<RefreshStep> => {
        const auth = await refreshHumanSession();
        const tokenOrg = decodeTokenOrgId(auth.access_token);
        const tabOrg = readActiveTenant();
        if (tokenOrg !== null && tabOrg === null) {
            const live = sessionRef.current;
            if (
                live !== null &&
                live.kind === "human" &&
                decodeTokenOrgId(live.token) !== tokenOrg
            ) {
                return adoptTokenOrg(auth, tokenOrg, "switch-failed");
            }
            writeActiveTenant(tokenOrg);
            return { auth, "navigated": false };
        }
        if (tokenOrg === null || tokenOrg === tabOrg) {
            return { auth, "navigated": false };
        }
        const stillMember = auth.user.organizations.some(
            (organization) => organization.org_id === tabOrg,
        );
        if (!stillMember) {
            return adoptTokenOrg(auth, tokenOrg, "access-ended");
        }
        if (tabOrg === null) return { auth, "navigated": false };
        let switched: Awaited<ReturnType<typeof switchOrg>>;
        try {
            switched = await switchOrg(tabOrg, auth.access_token);
        } catch {
            return adoptTokenOrg(auth, tokenOrg, "switch-failed");
        }
        if (decodeTokenOrgId(switched.access_token) !== tabOrg) {
            return adoptTokenOrg(auth, tokenOrg, "switch-failed");
        }
        return {
            auth: { ...auth, access_token: switched.access_token },
            "navigated": false,
        };
    }, [adoptTokenOrg]);

    const refreshForTab = useCallback(async (): Promise<string | null> => {
        if (sessionRef.current === null || sessionRef.current.kind !== "human") return null;
        const promise = (async (): Promise<string | null> => {
            try {
                const step = await refreshForTabStep();
                if (step.navigated) return null;
                navigationPendingRef.current = false;
                sessionGenerationRef.current += 1;
                setToken(step.auth.access_token);
                setSession((current) => {
                    if (current === null || current.kind !== "human") return current;
                    const next = humanSession(step.auth, current.orgs);
                    saveToTab(next);
                    sessionRef.current = next;
                    return next;
                });
                return step.auth.access_token;
            } catch {
                return null;
            }
        })();
        renewRef.current = promise;
        try {
            return await promise;
        } finally {
            if (renewRef.current === promise) renewRef.current = null;
        }
    }, [refreshForTabStep]);

    useEffect(() => {
        setRefreshHandler(refreshForTab);
        return () => setRefreshHandler(null);
    }, [refreshForTab]);

    const signIn = useCallback(async (token: string) => {
        const clean = token.trim();
        if (!clean) {
            throw new ApiError(400, "empty_token", translate("login.emptyToken"));
        }
        sessionGenerationRef.current += 1;
        setToken(clean);
        clearAvatarCache();
        clearActiveTenant();
        clearOrgNotice();
        try {
            const orgs = await loadOrgs();
            const copy = tokenSession(clean, orgs);
            saveToTab(copy);
            sessionRef.current = copy;
            setSession(copy);
            setExpired(false);
            setExternalLoginFailed(false);
            return copy;
        } catch (error) {
            setToken(null);
            throw error;
        }
    }, []);

    const adoptHuman = useCallback(async (auth: HumanAuth) => {
        sessionGenerationRef.current += 1;
        setToken(auth.access_token);
        clearAvatarCache();
        clearActiveTenant();
        clearOrgNotice();
        try {
            const orgs = await loadOrgs();
            const copy = humanSession(auth, orgs);
            const tokenOrg = decodeTokenOrgId(auth.access_token);
            if (tokenOrg !== null) {
                writeActiveTenant(tokenOrg);
            } else {
                clearActiveTenant();
            }
            clearOrgNotice();
            saveToTab(copy);
            sessionRef.current = copy;
            setSession(copy);
            setExpired(false);
            setExternalLoginFailed(false);
            return copy;
        } catch (error) {
            setToken(null);
            throw error;
        }
    }, []);

    const signInWithPassword = useCallback(async (email: string, password: string, totpCode?: string) => {
        const clean = email.trim();
        if (!clean) {
            throw new ApiError(400, "empty_email", translate("login.emptyEmail"));
        }
        if (password === "") {
            throw new ApiError(400, "empty_password", translate("login.emptyPassword"));
        }
        return adoptHuman(await loginWithPassword(clean, password, totpCode?.trim() || undefined));
    }, [adoptHuman]);

    const signUp = useCallback(
        async (payload: SignupPayload) => adoptHuman(await signupWithPassword(payload)),
        [adoptHuman],
    );

    const switchOrganization = useCallback(async (tenantId: string): Promise<void> => {
        if (switchingRef.current) {
            throw new OrgSwitchError("already-switching");
        }
        const current = sessionRef.current;
        if (current === null || current.kind !== "human") {
            throw new OrgSwitchError("no-human-session");
        }
        const previousTenant =
            readActiveTenant() ?? decodeTokenOrgId(current.token) ?? decodeTokenOrgId(getToken());
        switchingRef.current = true;
        setSwitching(true);
        let navigated = false;
        try {
            if (renewRef.current !== null) {
                await renewRef.current;
            }
            await waitForPendingRefresh();
            if (sessionRef.current === null || sessionRef.current.kind !== "human") {
                throw new OrgSwitchError("no-human-session");
            }
            const pinNow = readActiveTenant();
            if (previousTenant !== null && pinNow !== null && pinNow !== previousTenant) {
                throw new OrgSwitchError("switch-failed");
            }
            const bearer = getToken() ?? current.token;
            if (bearer === null || bearer === "") {
                throw new OrgSwitchError("switch-failed");
            }
            let switched: Awaited<ReturnType<typeof switchOrg>>;
            try {
                switched = await switchOrg(tenantId, bearer);
            } catch (error) {
                if (error instanceof ApiError && error.status === 403) {
                    throw new OrgSwitchError("not-a-member", error);
                }
                throw new OrgSwitchError("switch-failed", error);
            }
            writeActiveTenant(tenantId);
            let org: Org | undefined;
            let lookupFailure: unknown = null;
            let unmapped = false;
            try {
                const named = decodeTokenOrgId(switched.access_token);
                if (named !== null && named !== tenantId) {
                    throw new ApiError(502, "tenant_mismatch", translate("client.httpError", { status: 502 }));
                }
                const orgs = await loadOrgsWithToken(switched.access_token);
                org = orgs.find((candidate) => candidate.external_tenant_id === tenantId);
                if (org === undefined) unmapped = true;
            } catch (error) {
                lookupFailure = error;
            }
            if (org === undefined) {
                if (previousTenant !== null) {
                    try {
                        await switchOrg(previousTenant, switched.access_token);
                    } catch {
                    }
                    writeActiveTenant(previousTenant);
                } else {
                    clearActiveTenant();
                }
                if (lookupFailure !== null) {
                    throw new OrgSwitchError("lookup-failed", lookupFailure);
                }
                throw new OrgSwitchError(unmapped ? "org-not-mapped" : "lookup-failed");
            }
            navigated = true;
            clearAvatarCache();
            navigateToOrgHome(org.id);
            return await NEVER;
        } finally {
            if (!navigated) {
                switchingRef.current = false;
                setSwitching(false);
            }
        }
    }, []);

    useEffect(() => {
        alive.current = true;
        return () => {
            alive.current = false;
        };
    }, []);

    useEffect(() => {
        if (!configReady || booted.current) return;
        booted.current = true;

        async function boot(): Promise<void> {
            const fragmentToken = readFragmentToken(window.location.hash, config.token_param);
            if (fragmentToken !== null) {
                eraseFragment();
                setToken(null);
                saveToTab(null);
                sessionRef.current = null;
                setSession(null);
                try {
                    await signIn(fragmentToken);
                } catch {
                    if (!alive.current) return;
                    setExpired(false);
                    setExternalLoginFailed(true);
                } finally {
                    if (alive.current) setBooting(false);
                }
                return;
            }
            if (initial !== null && initial.kind === "token") {
                if (alive.current) setBooting(false);
                return;
            }
            let navigated = false;
            try {
                const step = await refreshForTabStep();
                navigated = step.navigated;
                if (!alive.current) return;
                if (sessionRef.current !== null) return;
                if (step.navigated) return;
                sessionGenerationRef.current += 1;
                setToken(step.auth.access_token);
                const orgs = await loadOrgs();
                if (!alive.current || sessionRef.current !== null) return;
                const restored = humanSession(step.auth, orgs);
                saveToTab(restored);
                sessionRef.current = restored;
                setSession(restored);
                setExpired(false);
            } catch (error) {
                if (!alive.current) return;
                if (sessionRef.current !== null || getToken() !== null) return;
                if (initial !== null) {
                    saveToTab(null);
                    setExpired(error instanceof ApiError && error.unauthorized);
                }
            } finally {
                if (alive.current && !navigated) setBooting(false);
            }
        }

        void boot();
    }, [config.token_param, configReady, initial, refreshForTabStep, signIn]);

    const reloadOrgs = useCallback(async () => {
        const orgs = await loadOrgs(true);
        setSession((current) => {
            if (!current) return current;
            const copy: Session = { ...current, orgs };
            saveToTab(copy);
            return copy;
        });
    }, []);

    const clearExpiryNotice = useCallback(() => setExpired(false), []);

    const level = session?.level ?? "read";
    const memberships = useMemo<Membership[]>(() => {
        if (session === null || session.kind !== "human" || session.user === null) return [];
        return buildMemberships(
            session.user,
            session.orgs,
            decodeTokenOrgId(session.token),
        );
    }, [session]);
    const value = useMemo<Context>(
        () => ({
            session,
            "expired": expired,
            "booting": booting,
            "role": session?.role ?? null,
            level,
            "canWrite": levelCanWrite(level),
            "canAdmin": levelCanAdmin(level),
            "externalLoginFailed": externalLoginFailed,
            "memberships": memberships,
            "switching": switching,
            "switchOrganization": switchOrganization,
            "refreshForTab": refreshForTab,
            "signIn": signIn,
            "signInWithPassword": signInWithPassword,
            "signUp": signUp,
            "adoptHumanSession": adoptHuman,
            "signOut": signOut,
            "reloadOrgs": reloadOrgs,
            "clearExpiryNotice": clearExpiryNotice,
        }),
        [
            session,
            expired,
            booting,
            externalLoginFailed,
            level,
            memberships,
            switching,
            switchOrganization,
            refreshForTab,
            signIn,
            signInWithPassword,
            signUp,
            adoptHuman,
            signOut,
            reloadOrgs,
            clearExpiryNotice,
        ],
    );

    return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

export function useSession(): Context {
    const context = useContext(SessionContext);
    if (!context) {
        throw new Error("useSession must be used inside <SessionProvider>");
    }
    return context;
}
