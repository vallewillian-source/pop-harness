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
import { translate } from "../i18n";
import {
    canAdmin as levelCanAdmin,
    canWrite as levelCanWrite,
    highestRole,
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
    type HumanAuth,
    type SignupPayload,
    type HumanUser,
} from "./human";
import { eraseFragment, readFragmentToken } from "./externalLogin";
import { useUiConfig, useUiConfigReady } from "../ui/UiConfigProvider";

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

function humanRole(user: HumanUser): SessionRole | null {
    return highestRole(user.organizations.flatMap((organization) => organization.roles));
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
    const role = humanRole(auth.user);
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

    useEffect(() => {
        sessionRef.current = session;
    }, [session]);

    const signOut = useCallback(() => {
        const current = sessionRef.current;
        const token = getToken();
        if (current !== null && current.kind === "human" && token !== null) {
            void logoutHumanSession(token);
        }
        setToken(null);
        saveToTab(null);
        sessionRef.current = null;
        setSession(null);
    }, []);

    useEffect(() => {
        whenExpired(() => {
            setExpired(true);
            signOut();
        });
        return () => whenExpired(null);
    }, [signOut]);

    const renew = useCallback(async (): Promise<string | null> => {
        if (sessionRef.current === null || sessionRef.current.kind !== "human") return null;
        try {
            const auth = await refreshHumanSession();
            setToken(auth.access_token);
            setSession((current) => {
                if (current === null || current.kind !== "human") return current;
                const next = humanSession(auth, current.orgs);
                saveToTab(next);
                sessionRef.current = next;
                return next;
            });
            return auth.access_token;
        } catch {
            return null;
        }
    }, []);

    useEffect(() => {
        setRefreshHandler(renew);
        return () => setRefreshHandler(null);
    }, [renew]);

    const signIn = useCallback(async (token: string) => {
        const clean = token.trim();
        if (!clean) {
            throw new ApiError(400, "empty_token", translate("login.emptyToken"));
        }
        setToken(clean);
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
        setToken(auth.access_token);
        try {
            const orgs = await loadOrgs();
            const copy = humanSession(auth, orgs);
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
            try {
                const auth = await refreshHumanSession();
                if (!alive.current) return;
                if (sessionRef.current !== null) return;
                setToken(auth.access_token);
                const orgs = await loadOrgs();
                if (!alive.current || sessionRef.current !== null) return;
                const restored = humanSession(auth, orgs);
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
                if (alive.current) setBooting(false);
            }
        }

        void boot();
    }, [config.token_param, configReady, initial, signIn]);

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
