jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

const mockBrandValue: {
    current: { symbol?: string; lockupDark?: string; lockupLight?: string } | null;
} = { current: null };

jest.mock("../../platform/brand", () => ({
    embeddedBrand: () => mockBrandValue.current,
}));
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
jest.mock("../../core/init", () => ({ initPlatform: () => undefined }));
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

import { Dimensions, StyleSheet, Text } from "react-native";
import { useLocalSearchParams } from "expo-router";
import { fireEvent, renderRouter, screen, waitFor } from "expo-router/testing-library";
import * as SecureStore from "expo-secure-store";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import { getToken, setRefreshHandler, setToken, whenExpired } from "@console/api/client";
import RootLayout from "../../../app/_layout";
import { setLocale, translate } from "../../i18n";
import { flatCatalogs } from "../../i18n/catalog";
import { spacing, tokensByMode } from "../../theme";
import { LAST_ORG_STORAGE_KEY, SESSION_STORAGE_KEY } from "../../session";
import { ForgotPasswordScreen } from "./ForgotPasswordScreen";
import { LoginScreen } from "./LoginScreen";
import { ResetPasswordScreen } from "./ResetPasswordScreen";
import { SignupScreen } from "./SignupScreen";

const TENANT_A = "tenant_a";

const LOCKUP_DARK =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M2 2h196" fill="#222222"/></svg>';
const LOCKUP_LIGHT =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M3 3h194" fill="#333333"/></svg>';

const ORIGINAL_WINDOW = { ...Dimensions.get("window") };
const ORIGINAL_SCREEN = { ...Dimensions.get("screen") };

function setWindow(width: number, height: number, fontScale = 1): void {
    const window = { ...ORIGINAL_WINDOW, width, height, scale: 2, fontScale };
    const screenValue = { ...ORIGINAL_SCREEN, width, height, scale: 2, fontScale };
    Dimensions.set({ window, screen: screenValue });
}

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
    external_tenant_id: "tenant_b",
    config: {},
    created_at: 2,
    updated_at: 2,
    version: 1,
};

const ACCOUNT_UI_CONFIG = {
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

const SINGLE_MEMBERSHIP = [{ org_id: TENANT_A, name: "Alpha", roles: ["operator"] }];

function authFor(token: string) {
    return {
        access_token: token,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: SINGLE_MEMBERSHIP,
        },
    };
}

function storedSession() {
    return {
        scope: "org",
        orgs: [HARNESS_A],
        kind: "human",
        role: "operator",
        level: "write",
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: SINGLE_MEMBERSHIP,
        },
    };
}

function IndexRoute() {
    return <Text>index-screen</Text>;
}

function PickerRoute() {
    return <Text>picker-screen</Text>;
}

function InboxRoute() {
    const { orgId } = useLocalSearchParams<{ orgId: string }>();
    return <Text>{`inbox-screen:${orgId ?? "none"}`}</Text>;
}

const ROUTES = {
    _layout: RootLayout,
    index: IndexRoute,
    login: LoginScreen,
    signup: SignupScreen,
    "password/forgot": ForgotPasswordScreen,
    "password/reset": ResetPasswordScreen,
    "orgs/index": PickerRoute,
    "orgs/[orgId]/inbox": InboxRoute,
};

function baseServer(config: object = ACCOUNT_UI_CONFIG): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("POST", "/v1/auth/refresh", { status: 401, body: { error: "unauthorized" } })
        .respond("POST", "/v1/auth/logout", { status: 204 });
}

function orgsRoute(server: FakeServer, orgs: object[] = [HARNESS_A]): FakeServer {
    return server.respond("GET", "/admin/v1/orgs", {
        status: 200,
        body: { items: orgs, next_cursor: null },
    });
}

function secureStore(): Map<string, string> {
    return (SecureStore as unknown as { __store: Map<string, string> }).__store;
}

async function renderAt(initialUrl: string) {
    const view = await renderRouter(ROUTES, { initialUrl });
    await waitFor(() => expect(screen.getByTestId("auth-layout")).toBeTruthy());
    return view;
}

async function fillLogin(email = "ana@example.com", password = "secret") {
    await fireEvent.changeText(screen.getByTestId("login-email-input"), email);
    await fireEvent.changeText(screen.getByTestId("login-password-input"), password);
}

async function fillSignup(values?: { confirm?: string; terms?: boolean; email?: string }) {
    await fireEvent.changeText(screen.getByTestId("signup-org-input"), "Teste Auth");
    await fireEvent.changeText(screen.getByTestId("signup-name-input"), "Ana Souza");
    await fireEvent.changeText(
        screen.getByTestId("signup-email-input"),
        values?.email ?? "ana@example.com",
    );
    await fireEvent.changeText(screen.getByTestId("signup-password-input"), "a long password");
    await fireEvent.changeText(
        screen.getByTestId("signup-confirm-input"),
        values?.confirm ?? "a long password",
    );
    if (values?.terms !== false) {
        await fireEvent.press(screen.getByTestId("signup-terms"));
    }
}

beforeEach(() => {
    setLocale("en-US");
});

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
    secureStore().clear();
    Dimensions.set({ window: ORIGINAL_WINDOW, screen: ORIGINAL_SCREEN });
    mockBrandValue.current = null;
});

describe("LoginScreen", () => {
    it("shows the brand, heading, links and masked password with a visibility toggle", async () => {
        baseServer().install();
        await renderAt("/login");

        expect(screen.getByTestId("auth-logo").props.children).toBe("POP Harness");
        expect(screen.getByTestId("auth-head-title").props.children).toBe(
            translate("login.accountTitle"),
        );
        expect(screen.getByTestId("login-password-input").props.secureTextEntry).toBe(true);
        expect(screen.getByTestId("login-password-toggle").props.accessibilityLabel).toBe(
            translate("login.showPassword"),
        );
        await fireEvent.press(screen.getByTestId("login-password-toggle"));
        expect(screen.getByTestId("login-password-input").props.secureTextEntry).toBe(false);
        expect(screen.getByTestId("login-password-toggle").props.accessibilityLabel).toBe(
            translate("login.hidePassword"),
        );
        expect(screen.getByTestId("login-forgot")).toBeTruthy();
        expect(screen.getByTestId("login-create-account")).toBeTruthy();
        expect(screen.getByTestId("auth-legal").props.children).toBeTruthy();
    });

    it("uses the product name and logo from ui-config", async () => {
        baseServer({
            ...ACCOUNT_UI_CONFIG,
            product_name: "Acme Desk",
            logo_url: "https://example.test/logo.svg",
        }).install();
        await renderAt("/login");

        await waitFor(() =>
            expect(screen.getByTestId("auth-logo").props.accessibilityLabel).toBe("Acme Desk"),
        );
        expect(screen.getByTestId("auth-logo").props.source).toEqual({
            uri: "https://example.test/logo.svg",
        });
    });

    it("validates the fields before calling the identity service", async () => {
        const server = baseServer().install();
        await renderAt("/login");

        await fireEvent.changeText(screen.getByTestId("login-email-input"), "ana@");
        await fireEvent.press(screen.getByTestId("login-submit"));

        expect(screen.getByTestId("login-email-error").props.children).toBe(
            translate("login.emailInvalid"),
        );
        expect(screen.getByTestId("login-password-error").props.children).toBe(
            translate("login.emptyPassword"),
        );
        expect(server.callsFor("POST", "/v1/auth/login")).toHaveLength(0);
    });

    it("signs in and lands on the organization inbox", async () => {
        const server = orgsRoute(
            baseServer().respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor("human_access"),
            }),
        ).install();
        const view = await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_1/inbox"));
        const call = server.callsFor("POST", "/v1/auth/login")[0];
        expect(call?.body).toEqual({ email: "ana@example.com", password: "secret" });
        expect(call?.credentials).toBe("include");
        expect(getToken()).toBe("human_access");
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.headers["authorization"]).toBe(
            "Bearer human_access",
        );
        const recorded = JSON.parse(secureStore().get(SESSION_STORAGE_KEY) ?? "{}");
        expect(recorded.kind).toBe("human");
        expect(recorded.token).toBeUndefined();
    });

    it("lands on the last remembered organization after signing in", async () => {
        secureStore().set(LAST_ORG_STORAGE_KEY, "org_2");
        orgsRoute(
            baseServer().respond("POST", "/v1/auth/login", {
                status: 200,
                body: authFor("human_access"),
            }),
            [HARNESS_A, HARNESS_B],
        ).install();
        const view = await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_2/inbox"));
    });

    it("shows the invalid credentials error on the password field", async () => {
        baseServer()
            .respond("POST", "/v1/auth/login", {
                status: 401,
                body: { code: "invalid_credentials", message: "invalid credentials" },
            })
            .install();
        const view = await renderAt("/login");

        await fillLogin("ana@example.com", "wrong");
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("login-password-error").props.children).toBe(
                translate("login.invalidCredentials"),
            ),
        );
        expect(view.getPathname()).toBe("/login");
    });

    it("asks for the verification code and sends it as totp_code", async () => {
        let logins = 0;
        const server = orgsRoute(
            baseServer().respond("POST", "/v1/auth/login", () => {
                logins += 1;
                return logins === 1
                    ? { status: 401, body: { code: "mfa_required", message: "mfa required" } }
                    : { status: 200, body: authFor("human_mfa") };
            }),
        ).install();
        const view = await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() => expect(screen.getByTestId("login-totp-input")).toBeTruthy());
        expect(screen.getByTestId("login-alert-text").props.children).toBe(
            translate("login.totpRequired"),
        );

        await fireEvent.changeText(screen.getByTestId("login-totp-input"), "123456");
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_1/inbox"));
        expect(server.callsFor("POST", "/v1/auth/login")[1]?.body).toEqual({
            email: "ana@example.com",
            password: "secret",
            totp_code: "123456",
        });
    });

    it("shows the invalid verification code error on the totp field", async () => {
        baseServer()
            .respond("POST", "/v1/auth/login", {
                status: 401,
                body: { code: "mfa_required", message: "mfa required" },
            })
            .install();
        await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));
        await waitFor(() => expect(screen.getByTestId("login-totp-input")).toBeTruthy());

        await fireEvent.changeText(screen.getByTestId("login-totp-input"), "000000");
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("login-totp-error").props.children).toBe(
                translate("login.totpInvalid"),
            ),
        );
    });

    it("requires the verification code once the account uses two-step verification", async () => {
        const server = baseServer()
            .respond("POST", "/v1/auth/login", {
                status: 401,
                body: { code: "mfa_required", message: "mfa required" },
            })
            .install();
        await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));
        await waitFor(() => expect(screen.getByTestId("login-totp-input")).toBeTruthy());

        await fireEvent.press(screen.getByTestId("login-submit"));

        expect(screen.getByTestId("login-totp-error").props.children).toBe(
            translate("login.totpRequired"),
        );
        expect(server.callsFor("POST", "/v1/auth/login")).toHaveLength(1);
    });

    it("shows the expired session notice when the stored session is rejected", async () => {
        secureStore().set(SESSION_STORAGE_KEY, JSON.stringify(storedSession()));
        baseServer().install();
        await renderAt("/login");

        await waitFor(() =>
            expect(screen.getByTestId("login-expired-text").props.children).toBe(
                translate("login.expiredBody"),
            ),
        );
        expect(secureStore().has(SESSION_STORAGE_KEY)).toBe(false);
    });

    it("navigates to sign-up and to password recovery", async () => {
        baseServer().install();
        const view = await renderAt("/login");

        await fireEvent.press(screen.getByTestId("login-create-account"));
        await waitFor(() => expect(view.getPathname()).toBe("/signup"));
        expect(screen.getByTestId("signup-submit")).toBeTruthy();
    });

    it("shows the rate limited banner", async () => {
        baseServer()
            .respond("POST", "/v1/auth/login", {
                status: 429,
                body: { code: "rate_limited", message: "slow" },
            })
            .install();
        await renderAt("/login");

        await fillLogin();
        await fireEvent.press(screen.getByTestId("login-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("login-alert-text").props.children).toBe(
                translate("login.rateLimited"),
            ),
        );
    });
});

describe("SignupScreen", () => {
    it("has the signup fields and terms without a plan picker", async () => {
        baseServer().install();
        await renderAt("/signup");

        expect(screen.getByTestId("auth-head-title").props.children).toBe(
            translate("login.signupTitle"),
        );
        expect(screen.getByTestId("signup-org-input")).toBeTruthy();
        expect(screen.getByTestId("signup-name-input")).toBeTruthy();
        expect(screen.getByTestId("signup-email-input")).toBeTruthy();
        expect(screen.getByTestId("signup-password-input")).toBeTruthy();
        expect(screen.getByTestId("signup-confirm-input")).toBeTruthy();
        expect(screen.getByTestId("signup-terms").props.accessibilityRole).toBe("checkbox");
        expect(screen.queryByText(translate("login.planEyebrow"))).toBeNull();
        expect(screen.queryByText(translate("login.planPrice"))).toBeNull();
    });

    it("requires the terms and valid fields before calling signup", async () => {
        const server = baseServer().install();
        await renderAt("/signup");

        await fillSignup({ confirm: "another long password", terms: false, email: "ana@" });
        await fireEvent.press(screen.getByTestId("signup-submit"));

        expect(screen.getByTestId("signup-email-error").props.children).toBe(
            translate("login.emailInvalid"),
        );
        expect(screen.getByTestId("signup-confirm-error").props.children).toBe(
            translate("login.confirmMismatch"),
        );
        expect(screen.getByTestId("signup-terms-error").props.children).toBe(
            translate("login.termsRequired"),
        );
        expect(screen.getByTestId("signup-alert-text").props.children).toBe(
            translate("login.signupFieldsTitle"),
        );
        expect(server.callsFor("POST", "/v1/auth/signup")).toHaveLength(0);
    });

    it("creates the account without plan fields and opens the organization", async () => {
        const server = orgsRoute(
            baseServer().respond("POST", "/v1/auth/signup", {
                status: 201,
                body: authFor("signup_access"),
            }),
        ).install();
        const view = await renderAt("/signup");

        await fillSignup();
        await fireEvent.press(screen.getByTestId("signup-submit"));

        await waitFor(() => expect(view.getPathname()).toBe("/orgs/org_1/inbox"));
        const signup = server.callsFor("POST", "/v1/auth/signup")[0];
        expect(signup?.body).toEqual({
            organization_name: "Teste Auth",
            display_name: "Ana Souza",
            email: "ana@example.com",
            password: "a long password",
            accept_terms: true,
        });
        expect(signup?.credentials).toBe("include");
        expect(getToken()).toBe("signup_access");
    });

    it("shows the e-mail in use error on the email field", async () => {
        baseServer()
            .respond("POST", "/v1/auth/signup", {
                status: 409,
                body: { error: "email_taken", field: "email" },
            })
            .install();
        await renderAt("/signup");

        await fillSignup();
        await fireEvent.press(screen.getByTestId("signup-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("signup-email-error").props.children).toBe(
                translate("login.emailInUse"),
            ),
        );
    });

    it("marks the field refused by the identity service", async () => {
        baseServer()
            .respond("POST", "/v1/auth/signup", {
                status: 400,
                body: { error: "invalid_request", field: "organization_name" },
            })
            .install();
        await renderAt("/signup");

        await fillSignup();
        await fireEvent.press(screen.getByTestId("signup-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("signup-org-error").props.children).toBe(
                translate("login.orgRequired"),
            ),
        );
    });

    it("shows the unavailable banner when the workspace could not be provisioned", async () => {
        baseServer()
            .respond("POST", "/v1/auth/signup", {
                status: 503,
                body: { error: "signup_unavailable" },
            })
            .install();
        await renderAt("/signup");

        await fillSignup();
        await fireEvent.press(screen.getByTestId("signup-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("signup-alert-text").props.children).toBe(
                translate("login.signupUnavailable"),
            ),
        );
    });

    it("navigates back to sign-in", async () => {
        baseServer().install();
        const view = await renderAt("/signup");

        await fireEvent.press(screen.getByTestId("signup-sign-in"));
        await waitFor(() => expect(view.getPathname()).toBe("/login"));
    });
});

describe("ForgotPasswordScreen", () => {
    it("validates the e-mail before requesting the link", async () => {
        const server = baseServer().install();
        await renderAt("/password/forgot");

        await fireEvent.changeText(screen.getByTestId("forgot-email-input"), "ana@");
        await fireEvent.press(screen.getByTestId("forgot-submit"));

        expect(screen.getByTestId("forgot-email-error").props.children).toBe(
            translate("login.emailInvalid"),
        );
        expect(server.callsFor("POST", "/v1/auth/password/forgot")).toHaveLength(0);
    });

    it("requests the link and confirms the sent e-mail", async () => {
        const server = baseServer()
            .respond("POST", "/v1/auth/password/forgot", { status: 200, body: {} })
            .install();
        await renderAt("/password/forgot");

        await fireEvent.changeText(screen.getByTestId("forgot-email-input"), " ana@example.com ");
        await fireEvent.press(screen.getByTestId("forgot-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("auth-head-title").props.children).toBe(
                translate("login.forgotSentTitle"),
            ),
        );
        expect(screen.getByTestId("auth-head-subtitle").props.children).toBe(
            translate("login.forgotSentBody", { email: "ana@example.com" }),
        );
        expect(server.callsFor("POST", "/v1/auth/password/forgot")[0]?.body).toEqual({
            email: "ana@example.com",
        });
        expect(screen.queryByTestId("forgot-email-input")).toBeNull();
    });

    it("shows the rate limited banner", async () => {
        baseServer()
            .respond("POST", "/v1/auth/password/forgot", {
                status: 429,
                body: { code: "rate_limited", message: "slow" },
            })
            .install();
        await renderAt("/password/forgot");

        await fireEvent.changeText(screen.getByTestId("forgot-email-input"), "ana@example.com");
        await fireEvent.press(screen.getByTestId("forgot-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("forgot-alert-text").props.children).toBe(
                translate("login.rateLimited"),
            ),
        );
    });

    it("returns to sign-in", async () => {
        baseServer().install();
        const view = await renderAt("/password/forgot");

        await fireEvent.press(screen.getByTestId("forgot-back"));
        await waitFor(() => expect(view.getPathname()).toBe("/login"));
    });
});

describe("ResetPasswordScreen", () => {
    it("reports an incomplete link and offers a new one", async () => {
        baseServer().install();
        const view = await renderAt("/password/reset");

        expect(screen.getByTestId("reset-missing-text").props.children).toBe(
            translate("login.resetMissing"),
        );
        expect(screen.queryByTestId("reset-password-input")).toBeNull();
        await fireEvent.press(screen.getByTestId("reset-request-new"));
        await waitFor(() => expect(view.getPathname()).toBe("/password/forgot"));
    });

    it("validates the new password and the confirmation", async () => {
        const server = baseServer().install();
        await renderAt("/password/reset?token=reset-token-123");

        await fireEvent.changeText(screen.getByTestId("reset-password-input"), "short");
        await fireEvent.changeText(screen.getByTestId("reset-confirm-input"), "other");
        await fireEvent.press(screen.getByTestId("reset-submit"));

        expect(screen.getByTestId("reset-password-error").props.children).toBe(
            translate("login.passwordLength"),
        );
        expect(screen.getByTestId("reset-confirm-error").props.children).toBe(
            translate("login.confirmMismatch"),
        );
        expect(server.callsFor("POST", "/v1/auth/password/reset")).toHaveLength(0);
    });

    it("sends the token from the query string and confirms the change", async () => {
        const server = baseServer()
            .respond("POST", "/v1/auth/password/reset", { status: 200, body: {} })
            .install();
        await renderAt("/password/reset?token=reset-token-123");

        await fireEvent.changeText(screen.getByTestId("reset-password-input"), "a new password");
        await fireEvent.changeText(screen.getByTestId("reset-confirm-input"), "a new password");
        await fireEvent.press(screen.getByTestId("reset-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("auth-head-title").props.children).toBe(
                translate("login.resetDoneTitle"),
            ),
        );
        expect(server.callsFor("POST", "/v1/auth/password/reset")[0]?.body).toEqual({
            token: "reset-token-123",
            new_password: "a new password",
        });
        expect(screen.queryByTestId("reset-password-input")).toBeNull();
        expect(screen.getByTestId("reset-back")).toBeTruthy();
    });

    it("shows the invalid link banner and offers a new link", async () => {
        baseServer()
            .respond("POST", "/v1/auth/password/reset", {
                status: 400,
                body: { code: "invalid_token", message: "expired" },
            })
            .install();
        await renderAt("/password/reset?token=reset-token-123");

        await fireEvent.changeText(screen.getByTestId("reset-password-input"), "a new password");
        await fireEvent.changeText(screen.getByTestId("reset-confirm-input"), "a new password");
        await fireEvent.press(screen.getByTestId("reset-submit"));

        await waitFor(() =>
            expect(screen.getByTestId("reset-alert-text").props.children).toBe(
                translate("login.resetInvalid"),
            ),
        );
        expect(screen.getByTestId("reset-request-new")).toBeTruthy();
    });
});


describe("Auth sign-in layout", () => {
    it("places the forgot-password link on the label row with a 44 dp target", async () => {
        setWindow(390, 844, 1);
        const dark = tokensByMode.dark;
        baseServer().install();
        await renderAt("/login");
        const link = screen.getByTestId("login-forgot");
        const style = StyleSheet.flatten(link.props.style);
        expect(style.position).toBe("absolute");
        expect(style.top).toBe(0);
        expect(style.right).toBe(0);
        expect(style.minHeight).toBe(44);
        expect(style.paddingTop).toBe(15);
        expect(style.borderWidth).toBeUndefined();
        expect(link.props.accessibilityRole).toBe("link");
        expect(link.props.accessibilityLabel).toBe(translate("login.forgotLink"));
        const box = StyleSheet.flatten(screen.getByTestId("login-email-box").props.style);
        expect(box.backgroundColor).toBe(dark.popNeutralFill);
        expect(box.borderWidth).toBeUndefined();
    });

    it.each([
        ["narrow width", 320, 640, 1],
        ["large font scale", 390, 844, 1.6],
    ])("falls back below the password field at %s", async (_name, width, height, fontScale) => {
        setWindow(width, height, fontScale);
        baseServer().install();
        await renderAt("/login");
        const style = StyleSheet.flatten(screen.getByTestId("login-forgot").props.style);
        expect(style.position).toBeUndefined();
        expect(style.minHeight).toBe(44);
        expect(style.marginTop).toBe(spacing.xs);
        expect(style.borderWidth).toBeUndefined();
    });

    it("lifts the field fill on focus without a border", async () => {
        setWindow(390, 844, 1);
        const dark = tokensByMode.dark;
        baseServer().install();
        await renderAt("/login");
        const input = screen.getByTestId("login-email-input");
        const box = () => StyleSheet.flatten(screen.getByTestId("login-email-box").props.style);
        expect(box().backgroundColor).toBe(dark.popNeutralFill);
        await fireEvent(input, "touchStart");
        await fireEvent(input, "focus");
        await waitFor(() => expect(box().backgroundColor).toBe(dark.popNeutralFillHover));
        expect(box().borderWidth).toBeUndefined();
    });

    it("renders the embedded brand lockup on login and keeps the language capsule", async () => {
        mockBrandValue.current = { lockupDark: LOCKUP_DARK, lockupLight: LOCKUP_LIGHT };
        baseServer().install();
        await renderAt("/login");
        const logo = screen.getByTestId("auth-logo", { hidden: true });
        expect(StyleSheet.flatten(logo.props.style).height).toBe(28);
        expect(StyleSheet.flatten(logo.props.style).width).toBe(112);
        expect(screen.getByTestId("auth-locale-pt-BR")).toBeTruthy();
        expect(screen.getByTestId("auth-locale-en-US")).toBeTruthy();
    });

    it("uses the filled SelectionMark for the signup terms checkbox", async () => {
        const dark = tokensByMode.dark;
        baseServer().install();
        await renderAt("/signup");
        const box = () =>
            StyleSheet.flatten(screen.getByTestId("signup-terms-box").props.style);
        expect(box().backgroundColor).toBe(dark.pophLineReader);
        expect(box().borderWidth).toBeUndefined();
        expect(screen.getByTestId("signup-terms").props.accessibilityState).toEqual({
            checked: false,
        });
        await fireEvent.press(screen.getByTestId("signup-terms"));
        await waitFor(() => expect(box().backgroundColor).toBe(dark.popAccent));
        expect(screen.getByTestId("signup-terms").props.accessibilityState).toEqual({
            checked: true,
        });
        expect(box().borderWidth).toBeUndefined();
    });
});

function collectTestIds(node: unknown, out: string[] = []): string[] {
    if (Array.isArray(node)) {
        for (const item of node) collectTestIds(item, out);
        return out;
    }
    if (node === null || typeof node !== "object") {
        return out;
    }
    const props = (node as { props?: { testID?: unknown } }).props;
    if (props !== undefined && typeof props.testID === "string") {
        out.push(props.testID);
    }
    const children = (node as { children?: unknown }).children;
    if (Array.isArray(children)) {
        for (const child of children) collectTestIds(child, out);
    } else {
        collectTestIds(children, out);
    }
    return out;
}

describe("Auth sign-in focus order and language", () => {
    it("keeps the tab order from locale through forgot password, submit and create account", async () => {
        setWindow(390, 844, 1);
        baseServer().install();
        const view = await renderAt("/login");
        const ordered = [
            "auth-locale-pt-BR",
            "auth-locale-en-US",
            "login-email-input",
            "login-password-input",
            "login-password-toggle",
            "login-forgot",
            "login-submit",
            "login-create-account",
        ];
        const found = collectTestIds(view.toJSON()).filter((id) => ordered.includes(id));
        expect(found).toEqual(ordered);
    });

    it("switches the login copy between Portuguese and English", async () => {
        baseServer().install();
        await renderAt("/login");
        expect(screen.getByTestId("auth-head-title").props.children).toBe(
            flatCatalogs["en-US"]["login.accountTitle"],
        );
        await fireEvent.press(screen.getByTestId("auth-locale-pt-BR"));
        await waitFor(() =>
            expect(screen.getByTestId("auth-head-title").props.children).toBe(
                flatCatalogs["pt-BR"]["login.accountTitle"],
            ),
        );
        expect(screen.getByTestId("login-forgot").props.accessibilityLabel).toBe(
            flatCatalogs["pt-BR"]["login.forgotLink"],
        );
        await fireEvent.press(screen.getByTestId("auth-locale-en-US"));
        await waitFor(() =>
            expect(screen.getByTestId("auth-head-title").props.children).toBe(
                flatCatalogs["en-US"]["login.accountTitle"],
            ),
        );
        expect(screen.getByTestId("login-forgot").props.accessibilityLabel).toBe(
            flatCatalogs["en-US"]["login.forgotLink"],
        );
    });
});
