jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-secure-store", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItemAsync: jest.fn(async (key: string) => store.get(key) ?? null),
        setItemAsync: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        deleteItemAsync: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});
jest.mock(
    "vitest",
    () => {
        const originals = new Map<string, { present: boolean; value: unknown }>();
        return {
            vi: {
                fn: jest.fn,
                stubGlobal(name: string, value: unknown) {
                    if (!originals.has(name)) {
                        originals.set(name, {
                            present: name in globalThis,
                            value: (globalThis as Record<string, unknown>)[name],
                        });
                    }
                    (globalThis as Record<string, unknown>)[name] = value;
                },
                unstubAllGlobals() {
                    for (const [name, entry] of originals) {
                        if (entry.present) {
                            (globalThis as Record<string, unknown>)[name] = entry.value;
                        } else {
                            delete (globalThis as Record<string, unknown>)[name];
                        }
                    }
                    originals.clear();
                },
            },
        };
    },
    { virtual: true },
);

import { useState, type ReactNode } from "react";
import { Text, TouchableOpacity, View } from "react-native";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as SecureStore from "expo-secure-store";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import {
    getToken,
    request,
    setRefreshHandler,
    setToken,
    whenExpired,
} from "@console/api/client";
import {
    agentAvatarCacheSize,
    clearAgentAvatarCache,
    requestAgentAvatarSource,
    useAgentAvatarSource,
} from "@console/api/agentAvatars";
import { avatarCacheSize, clearAvatarCache, requestAvatarSource } from "@console/api/avatars";
import type { UiConfig } from "@console/ui/config";
import { UiConfigProvider } from "../core/uiConfig";
import { OrgSwitchError } from "./orgs";
import { SessionProvider, useSession } from "./SessionProvider";
import {
    ACTIVE_TENANT_STORAGE_KEY,
    LAST_ORG_STORAGE_KEY,
    SESSION_STORAGE_KEY,
} from "./storageCore";

const ACCOUNT_CONFIG: UiConfig = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    plans_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "external",
    pop_auth: true,
    pop_flow: false,
    default_locale: "en-US",
    max_file_bytes: 20_971_520,
    modules: [],
};

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";

function jwt(tenantId: string, nonce: string): string {
    const payload = Buffer.from(
        JSON.stringify({ org_id: tenantId, sub: "usr_1", sid: "ses_1", jti: nonce }),
    )
        .toString("base64")
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

const TOKEN_A = jwt(TENANT_A, "a");
const TOKEN_A2 = jwt(TENANT_A, "a2");
const TOKEN_B = jwt(TENANT_B, "b");

const HARNESS_A = {
    id: "org_1",
    name: "Alpha",
    slug: "alpha",
    status: "active",
    external_tenant_id: TENANT_A,
    config: {},
    created_at: 1,
    updated_at: 1,
    version: 1,
};
const HARNESS_B = {
    id: "org_2",
    name: "Beta",
    slug: "beta",
    status: "active",
    external_tenant_id: TENANT_B,
    config: {},
    created_at: 2,
    updated_at: 2,
    version: 1,
};

const BOTH_MEMBERSHIPS = [
    { org_id: TENANT_A, name: "Alpha", roles: ["operator"] },
    { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
];

const SINGLE_MEMBERSHIP = [{ org_id: TENANT_A, name: "Alpha", roles: ["operator"] }];

function authFor(token: string, organizations = BOTH_MEMBERSHIPS) {
    return {
        access_token: token,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations,
        },
    };
}

function storedSession(organizations = BOTH_MEMBERSHIPS) {
    return {
        scope: "org",
        orgs: [HARNESS_A, HARNESS_B],
        kind: "human",
        role: "operator",
        level: "write",
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations,
        },
    };
}

function secureStore(): Map<string, string> {
    return (SecureStore as unknown as { __store: Map<string, string> }).__store;
}

function Probe() {
    const session = useSession();
    const [error, setError] = useState("");
    const run = (action: () => Promise<unknown>) => {
        setError("");
        void action().catch((reason: unknown) =>
            setError(
                reason instanceof OrgSwitchError
                    ? reason.kind
                    : reason instanceof Error
                      ? reason.message
                      : "error",
            ),
        );
    };
    const state = session.booting ? "booting" : "ready";
    const sessionState =
        session.session === null
            ? "none"
            : `${session.session.token}:${session.role ?? "none"}:${session.level}`;
    return (
        <View>
            <Text testID="state">{`${state}|${session.mode}|${
                session.expired ? "expired" : "fresh"
            }|${sessionState}|${session.activeOrgId ?? "no-org"}|${
                session.lastOrgId ?? "no-last"
            }|${session.switching ? "switching" : "idle"}`}</Text>
            <Text testID="memberships">
                {session.memberships
                    .map((membership) => `${membership.tenantId}:${membership.current ? "current" : "other"}`)
                    .join(",")}
            </Text>
            <Text testID="orgs">
                {session.session?.orgs.map((org) => org.id).join(",") ?? "none"}
            </Text>
            <Text testID="error">{error}</Text>
            <TouchableOpacity
                testID="login"
                onPress={() => run(() => session.signInWithPassword("ana@example.com", "secret"))}
            >
                <Text>login</Text>
            </TouchableOpacity>
            <TouchableOpacity
                testID="login-other"
                onPress={() => run(() => session.signInWithPassword("bia@example.com", "secret"))}
            >
                <Text>login-other</Text>
            </TouchableOpacity>
            <TouchableOpacity
                testID="refresh"
                onPress={() => run(() => session.refreshForTab())}
            >
                <Text>refresh</Text>
            </TouchableOpacity>
            <TouchableOpacity
                testID="signup"
                onPress={() =>
                    run(() =>
                        session.signUp({
                            organization_name: "Alpha",
                            display_name: "Ana",
                            email: "ana@example.com",
                            password: "secret",
                            accept_terms: true,
                        }),
                    )
                }
            >
                <Text>signup</Text>
            </TouchableOpacity>
            <TouchableOpacity
                testID="switch-b"
                onPress={() => run(() => session.switchOrg(TENANT_B))}
            >
                <Text>switch-b</Text>
            </TouchableOpacity>
            <TouchableOpacity testID="sign-out" onPress={() => run(() => session.signOut())}>
                <Text>sign-out</Text>
            </TouchableOpacity>
            <TouchableOpacity
                testID="concurrent"
                onPress={() =>
                    run(() =>
                        Promise.all([
                            request("/admin/v1/orgs?limit=200"),
                            request("/admin/v1/orgs?limit=200"),
                        ]),
                    )
                }
            >
                <Text>concurrent</Text>
            </TouchableOpacity>
            <TouchableOpacity testID="reload" onPress={() => run(() => session.reloadOrgs())}>
                <Text>reload</Text>
            </TouchableOpacity>
        </View>
    );
}

function AvatarProbe() {
    const session = useSession();
    const url = useAgentAvatarSource(
        session.activeOrgId ?? "",
        session.session === null ? "" : "agent_1",
        session.session === null ? null : "ver_1",
    );
    return <Text testID="avatar-probe">{url ?? "none"}</Text>;
}

function renderProvider(config: UiConfig = ACCOUNT_CONFIG, extra?: ReactNode) {
    const fetcher = jest.fn(async () =>
        new Response(JSON.stringify(config), {
            status: 200,
            headers: { "Content-Type": "application/json" },
        }),
    );
    return render(
        <UiConfigProvider fetcher={fetcher as unknown as typeof fetch}>
            <SessionProvider>
                <Probe />
                {extra}
            </SessionProvider>
        </UiConfigProvider>,
    );
}

function stateText(): string {
    return String(screen.getByTestId("state").props.children);
}

function avatarProbeText(): string {
    return String(screen.getByTestId("avatar-probe").props.children);
}

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    clearAvatarCache();
    clearAgentAvatarCache();
});

afterEach(() => {
    vi.unstubAllGlobals();
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
    secureStore().clear();
});

describe("SessionProvider", () => {
    it("restores the session on boot through refresh without storing the access token", async () => {
        const store = secureStore();
        store.set(SESSION_STORAGE_KEY, JSON.stringify(storedSession()));
        store.set(ACTIVE_TENANT_STORAGE_KEY, TENANT_A);
        store.set(LAST_ORG_STORAGE_KEY, "org_1");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 200, body: authFor(TOKEN_A) })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A, HARNESS_B], next_cursor: null },
            })
            .install();

        await renderProvider();

        await waitFor(
            () =>
                expect(stateText()).toContain(
                    `ready|account|fresh|${TOKEN_A}:operator:write`,
                ),
            { timeout: 10_000 },
        );
        expect(stateText()).toContain("|org_1|org_1|idle");
        expect(getToken()).toBe(TOKEN_A);
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(1);
        const orgCalls = server.callsFor("GET", "/admin/v1/orgs");
        expect(orgCalls).toHaveLength(1);
        expect(orgCalls[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        const recorded = JSON.parse(store.get(SESSION_STORAGE_KEY) ?? "{}");
        expect(recorded.token).toBeUndefined();
        expect(recorded.kind).toBe("human");
    }, 15_000);

    it("logs in, sets the console token and refreshes once for concurrent 401 responses", async () => {
        let refreshes = 0;
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                if (refreshes === 1) return { status: 401, body: { error: "unauthorized" } };
                return { status: 200, body: authFor(TOKEN_A2) };
            })
            .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
            .respond("GET", "/admin/v1/orgs", (call) => {
                orgCalls += 1;
                if (orgCalls === 1) {
                    return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
                }
                if (call.headers["authorization"] === `Bearer ${TOKEN_A}`) {
                    return { status: 401, body: { error: "unauthorized" } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));

        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        expect(getToken()).toBe(TOKEN_A);
        const refreshesBefore = server.callsFor("POST", "/v1/auth/refresh").length;

        await fireEvent.press(screen.getByTestId("concurrent"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A2}:`));

        expect(server.callsFor("POST", "/v1/auth/refresh").length - refreshesBefore).toBe(1);
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(5);
        expect(getToken()).toBe(TOKEN_A2);
        const recorded = JSON.parse(secureStore().get(SESSION_STORAGE_KEY) ?? "{}");
        expect(recorded.token).toBeUndefined();
    });

    it("signs up with an account and adopts the returned session", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/signup", {
                status: 200,
                body: authFor(TOKEN_A, SINGLE_MEMBERSHIP),
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));

        await fireEvent.press(screen.getByTestId("signup"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        const signupCall = server.callsFor("POST", "/v1/auth/signup")[0];
        expect(signupCall?.body).toMatchObject({
            organization_name: "Alpha",
            display_name: "Ana",
            email: "ana@example.com",
            accept_terms: true,
        });
        expect(signupCall?.credentials).toBe("include");
        expect(getToken()).toBe(TOKEN_A);
    });

    it("enters the expired state when a 401 persists after refresh", async () => {
        let refreshes = 0;
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                if (refreshes === 1) return { status: 401, body: { error: "unauthorized" } };
                return { status: 401, body: { error: "invalid authentication" } };
            })
            .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
            .respond("GET", "/admin/v1/orgs", () => {
                orgCalls += 1;
                if (orgCalls === 1) {
                    return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
                }
                return { status: 401, body: { error: "unauthorized" } };
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));

        await fireEvent.press(screen.getByTestId("reload"));
        await waitFor(() => expect(stateText()).toContain("ready|account|expired|none"));
        await waitFor(() => expect(secureStore().has(SESSION_STORAGE_KEY)).toBe(false));
        expect(getToken()).toBeNull();
        expect(secureStore().has(ACTIVE_TENANT_STORAGE_KEY)).toBe(false);
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(2);
        expect(server.callsFor("POST", "/v1/auth/logout").length).toBeGreaterThanOrEqual(1);
    });

    it("remembers the last organization and switches organizations for multi-org users", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", {
                status: 200,
                body: { access_token: TOKEN_B, token_type: "Bearer", expires_in: 600 },
            })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items:
                        call.headers["authorization"] === `Bearer ${TOKEN_B}`
                            ? [HARNESS_B]
                            : [HARNESS_A],
                    next_cursor: null,
                },
            }))
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        expect(String(screen.getByTestId("memberships").props.children)).toBe(
            "tenant_a:current,tenant_b:other",
        );

        await fireEvent.press(screen.getByTestId("switch-b"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_B}:viewer:read`));

        expect(stateText()).toContain("|org_2|org_2|idle");
        expect(String(screen.getByTestId("memberships").props.children)).toBe(
            "tenant_a:other,tenant_b:current",
        );
        expect(String(screen.getByTestId("orgs").props.children)).toBe("org_2");
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(1);
        expect(switches[0]?.body).toEqual({ org_id: TENANT_B });
        expect(switches[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(switches[0]?.credentials).toBe("include");
        expect(getToken()).toBe(TOKEN_B);
        const store = secureStore();
        expect(store.get(ACTIVE_TENANT_STORAGE_KEY)).toBe(TENANT_B);
        expect(store.get(LAST_ORG_STORAGE_KEY)).toBe("org_2");
        expect(JSON.parse(store.get(SESSION_STORAGE_KEY) ?? "{}").token).toBeUndefined();
    });

    it("reports a forbidden organization switch without dropping the session", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", {
                status: 403,
                body: { code: "forbidden", message: "not a member" },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));

        await fireEvent.press(screen.getByTestId("switch-b"));
        await waitFor(() =>
            expect(String(screen.getByTestId("error").props.children)).toContain("not-a-member"),
        );
        expect(stateText()).toContain(`fresh|${TOKEN_A}:`);
        expect(stateText()).toContain("|idle");
    });

    it("signs out by clearing the session storage and calling logout", async () => {
        secureStore().set(LAST_ORG_STORAGE_KEY, "org_1");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));

        await fireEvent.press(screen.getByTestId("sign-out"));
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none|no-org|org_1|idle"));

        const logout = server.callsFor("POST", "/v1/auth/logout");
        expect(logout).toHaveLength(1);
        expect(logout[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(getToken()).toBeNull();
        const store = secureStore();
        expect(store.has(SESSION_STORAGE_KEY)).toBe(false);
        expect(store.has(ACTIVE_TENANT_STORAGE_KEY)).toBe(false);
        expect(store.get(LAST_ORG_STORAGE_KEY)).toBe("org_1");
    });

    it("shows the unsupported state outside account mode without calling auth", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 200, body: authFor(TOKEN_A) })
            .install();

        await renderProvider({ ...ACCOUNT_CONFIG, pop_auth: false, auth_mode: "token" });

        await waitFor(() => expect(stateText()).toContain("ready|unsupported|fresh|none"));
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(0);
        expect(getToken()).toBeNull();
    });

    function avatarRoute(server: FakeServer): FakeServer {
        return server.respond("GET", "/avatar", {
            status: 200,
            text: "image-bytes",
            headers: { "content-type": "image/png", "cache-control": "private, max-age=60" },
        });
    }

    function accountAuth(token: string, id: string, email: string, name: string) {
        const base = authFor(token);
        return {
            ...base,
            user: { ...base.user, id, email, display_name: name },
        };
    }

    async function seedAvatarCaches(): Promise<void> {
        const contact = await requestAvatarSource({
            orgId: "org_1",
            conversationId: "conv_1",
            kind: "contact",
            version: "v1",
        });
        const agent = await requestAgentAvatarSource({
            orgId: "org_1",
            agentId: "agent_1",
            version: "v1",
        });
        expect(contact?.url).toMatch(/^blob:/);
        expect(agent?.url).toMatch(/^blob:/);
        expect(avatarCacheSize()).toBe(1);
        expect(agentAvatarCacheSize()).toBe(1);
    }

    function avatarBytesResponse(onRead?: () => void): Response {
        return {
            status: 200,
            ok: true,
            headers: new Headers({
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
            }),
            blob: async () => {
                onRead?.();
                return new Blob(["image-bytes"]);
            },
            arrayBuffer: async () => {
                onRead?.();
                return new TextEncoder().encode("image-bytes").buffer;
            },
            text: async () => "image-bytes",
        } as unknown as Response;
    }

    function requestUrl(input: RequestInfo | URL): string {
        return typeof input === "string"
            ? input
            : input instanceof URL
              ? input.toString()
              : input.url;
    }

    it("clears both avatar caches on sign-out", async () => {
        const server = avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 401,
                    body: { error: "unauthorized" },
                })
                .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
                .respond("GET", "/admin/v1/orgs?limit=200", {
                    status: 200,
                    body: { items: [HARNESS_A], next_cursor: null },
                })
                .respond("POST", "/v1/auth/logout", { status: 204 }),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();
        expect(revokeObjectURL).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("sign-out"));
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledTimes(2);
        expect(server.callsFor("POST", "/v1/auth/logout")).toHaveLength(1);
    });

    it("clears both avatar caches when the session expires", async () => {
        let orgCalls = 0;
        avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 401,
                    body: { error: "unauthorized" },
                })
                .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
                .respond("GET", "/admin/v1/orgs?limit=200", () => {
                    orgCalls += 1;
                    if (orgCalls === 1) {
                        return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
                    }
                    return { status: 401, body: { error: "unauthorized" } };
                })
                .respond("POST", "/v1/auth/logout", { status: 204 }),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();

        await fireEvent.press(screen.getByTestId("reload"));
        await waitFor(() => expect(stateText()).toContain("ready|account|expired|none"));
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledTimes(2);
    });

    it("clears both avatar caches when signing in with another account", async () => {
        avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 401,
                    body: { error: "unauthorized" },
                })
                .respond("POST", "/v1/auth/login", (call) => {
                    const body = call.body as { email?: string } | undefined;
                    if (body?.email === "bia@example.com") {
                        return {
                            status: 200,
                            body: accountAuth(TOKEN_A2, "usr_2", "bia@example.com", "Bia"),
                        };
                    }
                    return { status: 200, body: authFor(TOKEN_A) };
                })
                .respond("GET", "/admin/v1/orgs?limit=200", {
                    status: 200,
                    body: { items: [HARNESS_A], next_cursor: null },
                })
                .respond("POST", "/v1/auth/logout", { status: 204 }),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();

        await fireEvent.press(screen.getByTestId("login-other"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A2}:`));
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledTimes(2);
    });

    it("clears both avatar caches on organization switch", async () => {
        avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 401,
                    body: { error: "unauthorized" },
                })
                .respond("POST", "/v1/auth/login", {
                    status: 200,
                    body: authFor(TOKEN_A, BOTH_MEMBERSHIPS),
                })
                .respond("POST", "/v1/auth/switch-org", {
                    status: 200,
                    body: { access_token: TOKEN_B, token_type: "Bearer", expires_in: 600 },
                })
                .respond("GET", "/admin/v1/orgs?limit=200", (call) => ({
                    status: 200,
                    body: {
                        items:
                            call.headers["authorization"] === `Bearer ${TOKEN_B}`
                                ? [HARNESS_B]
                                : [HARNESS_A],
                        next_cursor: null,
                    },
                })),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();

        await fireEvent.press(screen.getByTestId("switch-b"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_B}:viewer:read`));
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledTimes(2);
    });

    it("keeps both avatar caches when an organization switch is refused", async () => {
        avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 401,
                    body: { error: "unauthorized" },
                })
                .respond("POST", "/v1/auth/login", {
                    status: 200,
                    body: authFor(TOKEN_A, BOTH_MEMBERSHIPS),
                })
                .respond("POST", "/v1/auth/switch-org", {
                    status: 403,
                    body: { code: "forbidden", message: "not a member" },
                })
                .respond("GET", "/admin/v1/orgs?limit=200", {
                    status: 200,
                    body: { items: [HARNESS_A], next_cursor: null },
                }),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();

        await fireEvent.press(screen.getByTestId("switch-b"));
        await waitFor(() =>
            expect(String(screen.getByTestId("error").props.children)).toContain("not-a-member"),
        );
        expect(stateText()).toContain(`fresh|${TOKEN_A}:`);
        expect(avatarCacheSize()).toBe(1);
        expect(agentAvatarCacheSize()).toBe(1);
        expect(revokeObjectURL).not.toHaveBeenCalled();
    });

    it("keeps both avatar caches when the token of the same session is refreshed", async () => {
        let refreshes = 0;
        avatarRoute(
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", () => {
                    refreshes += 1;
                    if (refreshes === 1) {
                        return { status: 401, body: { error: "unauthorized" } };
                    }
                    return { status: 200, body: authFor(TOKEN_A2) };
                })
                .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
                .respond("GET", "/admin/v1/orgs?limit=200", {
                    status: 200,
                    body: { items: [HARNESS_A], next_cursor: null },
                })
                .respond("POST", "/v1/auth/logout", { status: 204 }),
        ).install();

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await seedAvatarCaches();

        await fireEvent.press(screen.getByTestId("refresh"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A2}:`));
        expect(avatarCacheSize()).toBe(1);
        expect(agentAvatarCacheSize()).toBe(1);
        expect(revokeObjectURL).not.toHaveBeenCalled();
    });

    it("discards a delayed avatar response from the previous account after sign-out", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 401,
                body: { error: "unauthorized" },
            })
            .respond("POST", "/v1/auth/login", { status: 200, body: authFor(TOKEN_A) })
            .respond("GET", "/admin/v1/orgs?limit=200", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();
        const baseFetch = globalThis.fetch;
        let pending = 0;
        const gateState: { resolve: () => void } = { resolve: () => undefined };
        const gate = new Promise<void>((resolve) => {
            gateState.resolve = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                if (requestUrl(input).includes("/avatar")) {
                    pending += 1;
                    await gate;
                    return avatarBytesResponse();
                }
                return baseFetch(input as RequestInfo, init);
            }),
        );

        await renderProvider();
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));

        const contactPending = requestAvatarSource({
            orgId: "org_1",
            conversationId: "conv_1",
            kind: "contact",
            version: "v1",
        });
        const agentPending = requestAgentAvatarSource({
            orgId: "org_1",
            agentId: "agent_1",
            version: "v1",
        });
        await waitFor(() => expect(pending).toBe(2));

        await fireEvent.press(screen.getByTestId("sign-out"));
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);

        gateState.resolve();
        await expect(contactPending).resolves.toBeNull();
        await expect(agentPending).resolves.toBeNull();
        expect(avatarCacheSize()).toBe(0);
        expect(agentAvatarCacheSize()).toBe(0);
        expect(createObjectURL).not.toHaveBeenCalled();
    });

    it("does not show a delayed assistant photo from the previous account after switching accounts", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 401,
                body: { error: "unauthorized" },
            })
            .respond("POST", "/v1/auth/login", (call) => {
                const body = call.body as { email?: string } | undefined;
                if (body?.email === "bia@example.com") {
                    return {
                        status: 200,
                        body: accountAuth(TOKEN_A2, "usr_2", "bia@example.com", "Bia"),
                    };
                }
                return { status: 200, body: authFor(TOKEN_A) };
            })
            .respond("GET", "/admin/v1/orgs?limit=200", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();
        const baseFetch = globalThis.fetch;
        const resolvers: Array<(response: Response) => void> = [];
        const urls: string[] = [];
        let blobsRead = 0;
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url = requestUrl(input);
                if (url.includes("/avatar")) {
                    urls.push(url);
                    return await new Promise<Response>((resolve) => {
                        resolvers.push(resolve);
                    });
                }
                return baseFetch(input as RequestInfo, init);
            }),
        );

        await renderProvider(ACCOUNT_CONFIG, <AvatarProbe />);
        await waitFor(() => expect(stateText()).toContain("ready|account|fresh|none"));
        await fireEvent.press(screen.getByTestId("login"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A}:`));
        await waitFor(() => expect(resolvers).toHaveLength(1));
        expect(avatarProbeText()).toBe("none");

        await fireEvent.press(screen.getByTestId("login-other"));
        await waitFor(() => expect(stateText()).toContain(`fresh|${TOKEN_A2}:`));
        await waitFor(() => expect(resolvers).toHaveLength(2));

        resolvers[0]?.(avatarBytesResponse(() => (blobsRead += 1)));
        await waitFor(() => expect(blobsRead).toBe(1));
        expect(avatarProbeText()).toBe("none");
        expect(createObjectURL).not.toHaveBeenCalled();
        expect(agentAvatarCacheSize()).toBe(0);

        resolvers[1]?.(avatarBytesResponse(() => (blobsRead += 1)));
        await waitFor(() => expect(avatarProbeText()).toMatch(/^blob:avatar-/));
        expect(agentAvatarCacheSize()).toBe(1);
        expect(urls).toHaveLength(2);
        expect(urls[0]).toContain("/agents/agent_1/avatar");
    });
});
