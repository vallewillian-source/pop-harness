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
    setRefreshHandler,
    setToken,
    whenExpired,
    type Org,
} from "@console/api/client";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import {
    canAdmin as levelCanAdmin,
    canWrite as levelCanWrite,
    levelForRole,
    type AccessLevel,
    type SessionRole,
} from "@console/session/access";
import {
    loginWithPassword,
    logoutHumanSession,
    signupWithPassword,
    switchOrg as requestOrgSwitch,
    waitForPendingRefresh,
    type HumanAuth,
    type HumanUser,
    type SignupPayload,
} from "@console/session/human";
import { loginMode } from "@console/session/loginMode";
import { useUiConfig, useUiConfigReady } from "../core/uiConfig";
import { translate } from "../i18n";
import {
    OrgSwitchError,
    activeRole,
    buildMemberships,
    decodeTokenOrgId,
    findActiveOrg,
    loadOrgs,
    loadOrgsWithToken,
    type Membership,
} from "./orgs";
import { cookieRefreshTransport, createSessionRefresher, type RefreshTransport } from "./refresh";
import {
    sessionStore as defaultSessionStore,
    type SessionScope,
    type SessionStorage,
    type StoredSession,
} from "./storage";

export type Session = {
    token: string;
    scope: SessionScope;
    orgs: Org[];
    kind: "human";
    role: SessionRole | null;
    level: AccessLevel;
    user: HumanUser;
};

export type SessionMode = "account" | "unsupported";

export type SessionContextValue = {
    session: Session | null;
    expired: boolean;
    booting: boolean;
    mode: SessionMode;
    role: SessionRole | null;
    level: AccessLevel;
    canWrite: boolean;
    canAdmin: boolean;
    memberships: Membership[];
    switching: boolean;
    activeOrgId: string | null;
    lastOrgId: string | null;
    switchOrg: (tenantId: string) => Promise<Org>;
    switchOrganization: (tenantId: string) => Promise<Org>;
    refreshForTab: () => Promise<string | null>;
    signInWithPassword: (email: string, password: string, totpCode?: string) => Promise<Session>;
    signUp: (payload: SignupPayload) => Promise<Session>;
    adoptHumanSession: (auth: HumanAuth) => Promise<Session>;
    signOut: () => Promise<void>;
    reloadOrgs: () => Promise<void>;
    rememberOrg: (orgId: string) => Promise<void>;
    clearExpiryNotice: () => void;
};

const SessionContext = createContext<SessionContextValue | null>(null);

function clearAvatarCaches(): void {
    clearAvatarCache();
    clearAgentAvatarCache();
}

function tokenScope(token: string, orgs: Org[]): SessionScope {
    if (token.startsWith("pophg_")) return "global";
    if (token.startsWith("poph_")) return "org";
    return orgs.length > 1 ? "global" : "org";
}

function buildSession(auth: HumanAuth, orgs: Org[]): Session {
    const tokenOrg = decodeTokenOrgId(auth.access_token);
    const role = activeRole(auth.user, orgs, tokenOrg);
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

function toStored(session: Session): StoredSession {
    return {
        scope: session.scope,
        orgs: session.orgs,
        kind: "human",
        role: session.role,
        level: session.level,
        user: session.user,
    };
}

export function SessionProvider({
    children,
    storage = defaultSessionStore,
    refreshTransport = cookieRefreshTransport,
}: {
    children: ReactNode;
    storage?: SessionStorage;
    refreshTransport?: RefreshTransport;
}) {
    const config = useUiConfig();
    const configReady = useUiConfigReady();
    const mode: SessionMode =
        configReady && loginMode(config) !== "account" ? "unsupported" : "account";
    const refresher = useMemo(() => createSessionRefresher(refreshTransport), [refreshTransport]);
    const [session, setSession] = useState<Session | null>(null);
    const [booting, setBooting] = useState(true);
    const [expired, setExpired] = useState(false);
    const [switching, setSwitching] = useState(false);
    const [lastOrgId, setLastOrgId] = useState<string | null>(null);
    const sessionRef = useRef<Session | null>(null);
    const alive = useRef(true);
    const booted = useRef(false);
    const switchingRef = useRef(false);
    const renewRef = useRef<Promise<string | null> | null>(null);

    useEffect(() => {
        alive.current = true;
        return () => {
            alive.current = false;
        };
    }, []);

    const clearSession = useCallback(async () => {
        const current = sessionRef.current;
        const token = getToken();
        if (current !== null && token !== null) {
            void logoutHumanSession(token);
        }
        setToken(null);
        clearAvatarCaches();
        sessionRef.current = null;
        setSession(null);
        await storage.clearActiveTenant();
        await storage.clearSession();
    }, [storage]);

    const signOut = useCallback(async () => {
        const token = getToken();
        setToken(null);
        clearAvatarCaches();
        sessionRef.current = null;
        setSession(null);
        setExpired(false);
        switchingRef.current = false;
        setSwitching(false);
        await storage.clearActiveTenant();
        await storage.clearSession();
        if (token !== null) await logoutHumanSession(token);
    }, [storage]);

    const refreshWithActiveOrg = useCallback(async (auth: HumanAuth): Promise<HumanAuth> => {
        const tokenOrg = decodeTokenOrgId(auth.access_token);
        if (tokenOrg === null) return auth;
        const active = await storage.readActiveTenant();
        if (active === null) {
            await storage.writeActiveTenant(tokenOrg);
            return auth;
        }
        if (active === tokenOrg) return auth;
        const stillMember = auth.user.organizations.some(
            (organization) => organization.org_id === active,
        );
        if (!stillMember) {
            await storage.writeActiveTenant(tokenOrg);
            return auth;
        }
        try {
            const switched = await requestOrgSwitch(active, auth.access_token);
            if (decodeTokenOrgId(switched.access_token) === active) {
                return {
                    ...auth,
                    access_token: switched.access_token,
                    token_type: switched.token_type,
                    expires_in: switched.expires_in,
                };
            }
        } catch {
            await storage.writeActiveTenant(tokenOrg);
            return auth;
        }
        await storage.writeActiveTenant(tokenOrg);
        return auth;
    }, [storage]);

    const refreshForTab = useCallback(async (): Promise<string | null> => {
        if (sessionRef.current === null) return null;
        const promise = (async (): Promise<string | null> => {
            try {
                const raw = await refresher();
                if (sessionRef.current === null) return null;
                const auth = await refreshWithActiveOrg(raw);
                setToken(auth.access_token);
                const current = sessionRef.current;
                if (current !== null) {
                    const next = buildSession(auth, current.orgs);
                    sessionRef.current = next;
                    setSession(next);
                    await storage.writeSession(toStored(next));
                }
                return auth.access_token;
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
    }, [refresher, refreshWithActiveOrg, storage]);

    const adoptHuman = useCallback(async (auth: HumanAuth): Promise<Session> => {
        setToken(auth.access_token);
        clearAvatarCaches();
        try {
            const orgs = await loadOrgs();
            const next = buildSession(auth, orgs);
            const tokenOrg = decodeTokenOrgId(auth.access_token);
            if (tokenOrg !== null) {
                await storage.writeActiveTenant(tokenOrg);
            } else {
                await storage.clearActiveTenant();
            }
            await storage.writeSession(toStored(next));
            if (alive.current) {
                sessionRef.current = next;
                setSession(next);
                setExpired(false);
            }
            return next;
        } catch (error) {
            setToken(null);
            throw error;
        }
    }, [storage]);

    const signInWithPassword = useCallback(
        async (email: string, password: string, totpCode?: string): Promise<Session> => {
            const clean = email.trim();
            if (clean === "") {
                throw new ApiError(400, "empty_email", translate("login.emptyEmail"));
            }
            if (password === "") {
                throw new ApiError(400, "empty_password", translate("login.emptyPassword"));
            }
            const auth = await loginWithPassword(clean, password, totpCode?.trim() || undefined);
            return adoptHuman(auth);
        },
        [adoptHuman],
    );

    const signUp = useCallback(
        async (payload: SignupPayload): Promise<Session> => {
            const auth = await signupWithPassword(payload);
            return adoptHuman(auth);
        },
        [adoptHuman],
    );

    const switchOrg = useCallback(
        async (tenantId: string): Promise<Org> => {
            if (switchingRef.current) throw new OrgSwitchError("already-switching");
            const current = sessionRef.current;
            if (current === null) throw new OrgSwitchError("no-human-session");
            const previousTenant =
                (await storage.readActiveTenant()) ??
                decodeTokenOrgId(current.token) ??
                decodeTokenOrgId(getToken());
            switchingRef.current = true;
            setSwitching(true);
            try {
                if (renewRef.current !== null) await renewRef.current;
                await waitForPendingRefresh();
                const live = sessionRef.current;
                if (live === null) throw new OrgSwitchError("no-human-session");
                const bearer = getToken() ?? live.token;
                if (bearer === null || bearer === "") {
                    throw new OrgSwitchError("switch-failed");
                }
                let switched;
                try {
                    switched = await requestOrgSwitch(tenantId, bearer);
                } catch (error) {
                    if (error instanceof ApiError && error.status === 403) {
                        throw new OrgSwitchError("not-a-member", error);
                    }
                    throw new OrgSwitchError("switch-failed", error);
                }
                const named = decodeTokenOrgId(switched.access_token);
                if (named !== null && named !== tenantId) {
                    throw new OrgSwitchError("switch-failed");
                }
                let orgs: Org[];
                try {
                    orgs = await loadOrgsWithToken(switched.access_token);
                } catch (error) {
                    throw new OrgSwitchError("lookup-failed", error);
                }
                const org = orgs.find((candidate) => candidate.external_tenant_id === tenantId);
                if (org === undefined) {
                    if (previousTenant !== null) {
                        try {
                            await requestOrgSwitch(previousTenant, switched.access_token);
                        } catch {
                            throw new OrgSwitchError("org-not-mapped");
                        }
                    }
                    throw new OrgSwitchError("org-not-mapped");
                }
                const auth: HumanAuth = {
                    access_token: switched.access_token,
                    token_type: switched.token_type,
                    expires_in: switched.expires_in,
                    user: live.user,
                };
                setToken(switched.access_token);
                clearAvatarCaches();
                const next = buildSession(auth, orgs);
                sessionRef.current = next;
                setSession(next);
                await storage.writeActiveTenant(tenantId);
                await storage.writeLastOrgId(org.id);
                await storage.writeSession(toStored(next));
                if (alive.current) setLastOrgId(org.id);
                return org;
            } finally {
                switchingRef.current = false;
                setSwitching(false);
            }
        },
        [storage],
    );

    const reloadOrgs = useCallback(async () => {
        const orgs = await loadOrgs();
        const current = sessionRef.current;
        if (current === null) return;
        const role = activeRole(current.user, orgs, decodeTokenOrgId(current.token));
        const next: Session = { ...current, orgs, role, level: levelForRole(role) };
        sessionRef.current = next;
        setSession(next);
        await storage.writeSession(toStored(next));
    }, [storage]);

    const rememberOrg = useCallback(async (orgId: string) => {
        await storage.writeLastOrgId(orgId);
        if (alive.current) setLastOrgId(orgId);
    }, [storage]);

    const clearExpiryNotice = useCallback(() => setExpired(false), []);

    const boot = useCallback(async () => {
        let stored: StoredSession | null = null;
        try {
            const remembered = await storage.readLastOrgId();
            if (alive.current) setLastOrgId(remembered);
            stored = await storage.readSession();
            const raw = await refresher();
            const auth = await refreshWithActiveOrg(raw);
            setToken(auth.access_token);
            const orgs = await loadOrgs();
            const next = buildSession(auth, orgs);
            await storage.writeSession(toStored(next));
            if (!alive.current) return;
            sessionRef.current = next;
            setSession(next);
            setExpired(false);
        } catch (error) {
            setToken(null);
            if (!alive.current) return;
            if (sessionRef.current !== null) return;
            if (stored !== null) {
                clearAvatarCaches();
                await storage.clearSession();
                if (alive.current) setExpired(error instanceof ApiError && error.unauthorized);
            }
        } finally {
            if (alive.current) setBooting(false);
        }
    }, [storage, refresher, refreshWithActiveOrg]);

    useEffect(() => {
        if (!configReady) return;
        if (loginMode(config) !== "account") {
            setBooting(false);
            return;
        }
        if (booted.current) return;
        booted.current = true;
        void boot();
    }, [configReady, config, boot]);

    useEffect(() => {
        if (mode !== "account") {
            setRefreshHandler(null);
            whenExpired(null);
            return;
        }
        setRefreshHandler(refreshForTab);
        whenExpired(() => {
            setExpired(true);
            void clearSession();
        });
        return () => {
            setRefreshHandler(null);
            whenExpired(null);
        };
    }, [mode, refreshForTab, clearSession]);

    const role = session?.role ?? null;
    const level: AccessLevel = session?.level ?? "read";
    const memberships = useMemo<Membership[]>(() => {
        if (session === null) return [];
        return buildMemberships(session.user, session.orgs, decodeTokenOrgId(session.token));
    }, [session]);
    const activeOrgId = useMemo(() => {
        if (session === null) return null;
        const tokenOrg = decodeTokenOrgId(session.token);
        const matched =
            findActiveOrg(session.orgs, tokenOrg) ??
            (lastOrgId !== null ? findActiveOrg(session.orgs, lastOrgId) : undefined);
        return matched?.id ?? null;
    }, [session, lastOrgId]);

    const value = useMemo<SessionContextValue>(
        () => ({
            session,
            expired,
            booting,
            mode,
            role,
            level,
            canWrite: levelCanWrite(level),
            canAdmin: levelCanAdmin(level),
            memberships,
            switching,
            activeOrgId,
            lastOrgId,
            switchOrg,
            switchOrganization: switchOrg,
            refreshForTab,
            signInWithPassword,
            signUp,
            adoptHumanSession: adoptHuman,
            signOut,
            reloadOrgs,
            rememberOrg,
            clearExpiryNotice,
        }),
        [
            session,
            expired,
            booting,
            mode,
            role,
            level,
            memberships,
            switching,
            activeOrgId,
            lastOrgId,
            switchOrg,
            refreshForTab,
            signInWithPassword,
            signUp,
            adoptHuman,
            signOut,
            reloadOrgs,
            rememberOrg,
            clearExpiryNotice,
        ],
    );

    return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

export function useSession(): SessionContextValue {
    const context = useContext(SessionContext);
    if (!context) {
        throw new Error("useSession must be used inside <SessionProvider>");
    }
    return context;
}
