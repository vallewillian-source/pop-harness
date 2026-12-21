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
jest.mock("../core/init", () => ({ initPlatform: () => undefined }));
jest.mock("expo-status-bar", () => ({ StatusBar: () => null }));
jest.mock("@expo-google-fonts/ibm-plex-sans", () => ({
    IBMPlexSans_400Regular: 1,
    IBMPlexSans_600SemiBold: 2,
    IBMPlexSans_700Bold: 3,
    useFonts: () => [true, null],
}));
jest.mock("@expo-google-fonts/ibm-plex-mono", () => ({
    IBMPlexMono_400Regular: 4,
    useFonts: () => [true, null],
}));
jest.mock("@react-native-async-storage/async-storage", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItem: jest.fn(async (key: string) => store.get(key) ?? null),
        setItem: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        removeItem: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});

import { useState } from "react";
import { Text, TouchableOpacity, View } from "react-native";
import { useLocalSearchParams } from "expo-router";
import { fireEvent, renderRouter, screen, waitFor } from "expo-router/testing-library";
import * as SecureStore from "expo-secure-store";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import { getToken, setRefreshHandler, setToken, whenExpired } from "@console/api/client";
import RootLayout from "../../app/_layout";
import { guardDecision, isPublicAuthPath } from "./guard";
import { useSession } from "./SessionProvider";
import { LAST_ORG_STORAGE_KEY, SESSION_STORAGE_KEY } from "./storageCore";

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

const SINGLE_MEMBERSHIP = [{ org_id: TENANT_A, name: "Alpha", roles: ["operator"] }];
const BOTH_MEMBERSHIPS = [
    { org_id: TENANT_A, name: "Alpha", roles: ["operator"] },
    { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
];

const ACCOUNT_UI_CONFIG = {
    product_name: "POP Harness",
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

const TOKEN_UI_CONFIG = { ...ACCOUNT_UI_CONFIG, pop_auth: false, auth_mode: "token" };

function authFor(token: string, organizations = SINGLE_MEMBERSHIP) {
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

function secureStore(): Map<string, string> {
    return (SecureStore as unknown as { __store: Map<string, string> }).__store;
}

function IndexRoute() {
    return <Text>index-screen</Text>;
}

function LoginRoute() {
    const { signInWithPassword } = useSession();
    const [error, setError] = useState("");
    return (
        <View>
            <Text>login-screen</Text>
            <Text testID="login-error">{error}</Text>
            <TouchableOpacity
                testID="login-submit"
                onPress={() => {
                    void signInWithPassword("ana@example.com", "secret").catch((reason: unknown) =>
                        setError(reason instanceof Error ? reason.message : "error"),
                    );
                }}
            >
                <Text>sign in</Text>
            </TouchableOpacity>
        </View>
    );
}

function PickerRoute() {
    return <Text>picker-screen</Text>;
}

function InboxRoute() {
    const { orgId } = useLocalSearchParams<{ orgId: string }>();
    const { session } = useSession();
    return <Text>{`inbox-screen:${orgId ?? "none"}:${session?.token ?? "none"}`}</Text>;
}

const ROUTES = {
    _layout: RootLayout,
    index: IndexRoute,
    login: LoginRoute,
    "orgs/index": PickerRoute,
    "orgs/[orgId]/inbox": InboxRoute,
};

function installUiConfig(server: FakeServer, config: object) {
    return server.respond("GET", "/admin/v1/ui-config", { status: 200, body: config });
}

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
    secureStore().clear();
});

describe("guard decisions", () => {
    const base = {
        mode: "account" as const,
        booting: false,
        authenticated: false,
        pathname: "/orgs/org_1/inbox",
        orgs: [HARNESS_A],
        lastOrgId: null,
    };

    it("waits while booting and shows the unsupported screen outside account mode", () => {
        expect(guardDecision({ ...base, booting: true })).toEqual({ kind: "loading" });
        expect(guardDecision({ ...base, mode: "unsupported" })).toEqual({ kind: "unsupported" });
    });

    it("redirects unauthenticated users to login except on auth routes", () => {
        expect(guardDecision(base)).toEqual({ kind: "redirect", href: "/login" });
        expect(guardDecision({ ...base, pathname: "/login" })).toEqual({ kind: "allow" });
        expect(guardDecision({ ...base, pathname: "/signup" })).toEqual({ kind: "allow" });
        expect(guardDecision({ ...base, pathname: "/password/forgot" })).toEqual({ kind: "allow" });
        expect(guardDecision({ ...base, pathname: "/password/reset" })).toEqual({ kind: "allow" });
        expect(guardDecision({ ...base, pathname: "/orgs" })).toEqual({
            kind: "redirect",
            href: "/login",
        });
    });

    it("redirects authenticated users away from auth routes to the last organization or picker", () => {
        expect(
            guardDecision({ ...base, authenticated: true, pathname: "/login" }),
        ).toEqual({ kind: "redirect", href: "/orgs/org_1/inbox" });
        expect(
            guardDecision({
                ...base,
                authenticated: true,
                pathname: "/",
                orgs: [HARNESS_A, HARNESS_B],
                lastOrgId: "org_2",
            }),
        ).toEqual({ kind: "redirect", href: "/orgs/org_2/inbox" });
        expect(
            guardDecision({
                ...base,
                authenticated: true,
                pathname: "/login",
                orgs: [HARNESS_A, HARNESS_B],
                lastOrgId: null,
            }),
        ).toEqual({ kind: "redirect", href: "/orgs" });
        expect(
            guardDecision({ ...base, authenticated: true, pathname: "/orgs/org_1/inbox" }),
        ).toEqual({ kind: "allow" });
    });

    it("recognizes the public auth paths", () => {
        expect(isPublicAuthPath("/login/")).toBe(true);
        expect(isPublicAuthPath("/password/reset/")).toBe(true);
        expect(isPublicAuthPath("/orgs/org_1/inbox")).toBe(false);
    });
});

describe("route guard harness", () => {
    it("redirects an unauthenticated visit on a guarded route to login", async () => {
        const server = installUiConfig(new FakeServer(), ACCOUNT_UI_CONFIG)
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .install();

        const view = await renderRouter(ROUTES, { initialUrl: "/orgs/org_1/inbox" });

        await waitFor(() => expect(view.getPathname()).toBe("/login"));
        expect(screen.getByText("login-screen")).toBeTruthy();
        expect(server.callsFor("GET", "/admin/v1/ui-config").length).toBeGreaterThanOrEqual(1);
    });

    it("logs in against FakeServer and reaches a guarded organization route", async () => {
        const server = installUiConfig(new FakeServer(), ACCOUNT_UI_CONFIG)
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor(TOKEN_A, SINGLE_MEMBERSHIP),
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();

        const view = await renderRouter(ROUTES, { initialUrl: "/login" });
        await waitFor(() => expect(screen.getByText("login-screen")).toBeTruthy());

        await fireEvent.press(screen.getByTestId("login-submit"));
        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_1/inbox"));
        expect(screen.getByText(`inbox-screen:org_1:${TOKEN_A}`)).toBeTruthy();
        expect(getToken()).toBe(TOKEN_A);
    });

    it("lands on the last remembered organization after login", async () => {
        secureStore().set(LAST_ORG_STORAGE_KEY, "org_2");
        installUiConfig(new FakeServer(), ACCOUNT_UI_CONFIG)
            .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
            .respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A, HARNESS_B], next_cursor: null },
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();

        const view = await renderRouter(ROUTES, { initialUrl: "/login" });
        await waitFor(() => expect(screen.getByText("login-screen")).toBeTruthy());

        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_2/inbox"));
        expect(screen.getByText(`inbox-screen:org_2:${TOKEN_A}`)).toBeTruthy();
    });

    it("shows the unsupported sign-in mode screen outside account mode", async () => {
        const server = installUiConfig(new FakeServer(), TOKEN_UI_CONFIG)
            .respond("POST", "/v1/auth/refresh", { status: 200, body: authFor(TOKEN_A) })
            .install();

        const view = await renderRouter(ROUTES, { initialUrl: "/orgs/org_1/inbox" });

        await waitFor(() => expect(screen.getByTestId("unsupported-mode")).toBeTruthy());
        await waitFor(() =>
            expect(screen.getByText("Sign-in is not available here")).toBeTruthy(),
        );
        expect(view.getPathname()).toBe("/orgs/org_1/inbox");
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(0);
    });
});
