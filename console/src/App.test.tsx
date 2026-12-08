import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { App, LoginOrSignIn, SessionGate, TokenSignIn } from "./App";
import { getToken, setToken } from "./api/client";
import { translate } from "./i18n";
import { SessionProvider } from "./session/Session";
import { FakeServer } from "./testing/server";
import { stubLocation } from "./testing/location";
import { DEFAULT_UI_CONFIG, type UiConfig } from "./ui/config";
import { ThemeProvider } from "./ui/theme";
import { UiConfigProvider } from "./ui/UiConfigProvider";

const EXTERNAL: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    login_url: "https://identity.example.com/sign-in",
    return_param: "return_to",
};

// A generic external provider: another issuer, no pop-auth integration.
const GENERIC_EXTERNAL: UiConfig = {
    ...EXTERNAL,
    auth_mode: "external",
};

// The POP Atende installation, still carrying the legacy login URL of the old frontend.
const ACCOUNT: UiConfig = {
    ...EXTERNAL,
    auth_mode: "external",
    pop_auth: true,
};

const ACCOUNT_COMBINED: UiConfig = {
    ...EXTERNAL,
    auth_mode: "token+external",
    pop_auth: true,
};

const EXTERNAL_ADDRESS =
    "https://identity.example.com/sign-in?return_to=https%3A%2F%2Fconsole.example.com%2Forgs%2Forg_1%2Fagents%3Ftab%3Drouting";

function serve(
    config: UiConfig,
    orgs: { status: number; body?: unknown } = {
        status: 200,
        body: { items: [], next_cursor: null },
    },
) {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("POST", "/v1/auth/refresh", {
            status: 401,
            body: { error: "invalid authentication" },
        })
        .respond("GET", "/admin/v1/orgs", orgs)
        .install();
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/agents?tab=routing"]}>
            <ThemeProvider>
                <UiConfigProvider>
                <SessionProvider>
                    <Routes>
                        <Route
                            element={
                                <SessionGate>
                                    <Outlet />
                                </SessionGate>
                            }
                        >
                            <Route path="/orgs/:orgId/agents" element={<p>agent list</p>} />
                        </Route>
                        <Route path="/login" element={<LoginOrSignIn />} />
                    </Routes>
                </SessionProvider>
            </UiConfigProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    window.sessionStorage.clear();
    window.localStorage.clear();
    window.history.replaceState(null, "", "/");
});

describe("SessionGate", () => {
    it("sends the visitor without a session to the external login with the requested route", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing");
        serve(EXTERNAL);
        build();

        await waitFor(() => expect(location.assign).toHaveBeenCalledWith(EXTERNAL_ADDRESS));
        expect(screen.queryByText("agent list")).toBeNull();
        expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
    });

    it("keeps the built-in token login when no external login is configured", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing");
        serve(DEFAULT_UI_CONFIG);
        build();

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(location.assign).not.toHaveBeenCalled();
    });

    it("validates the token from the fragment, erases it and opens the requested route", async () => {
        window.history.replaceState(null, "", "/orgs/org_1/agents?tab=routing#token=abc");
        const server = serve(EXTERNAL);
        build();

        expect(await screen.findByText("agent list")).toBeInTheDocument();
        expect(getToken()).toBe("abc");
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.headers["authorization"]).toBe(
            "Bearer abc",
        );
        expect(window.location.hash).toBe("");
        expect(window.location.pathname).toBe("/orgs/org_1/agents");
        expect(window.location.search).toBe("?tab=routing");
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.token).toBe("abc");
    });

    it("shows the failure on the login screen for a refused fragment token and does not redirect again", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents#token=abc");
        const server = serve(EXTERNAL, { status: 401, body: { error: "unauthorized" } });
        build();

        expect(
            await screen.findByText(translate("login.externalLoginFailed")),
        ).toBeInTheDocument();
        expect(screen.queryByText("agent list")).toBeNull();
        expect(location.hash).toBe("");
        expect(location.assign).not.toHaveBeenCalled();
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(1);
        expect(getToken()).toBeNull();
    });

    it("keeps the handoff for a generic external provider with a login URL", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing");
        serve(GENERIC_EXTERNAL);
        build();

        await waitFor(() => expect(location.assign).toHaveBeenCalledWith(EXTERNAL_ADDRESS));
        expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
        expect(
            screen.queryByRole("link", { name: translate("login.createAccount") }),
        ).toBeNull();
    });
});

describe("token route", () => {
    function openTokenRoute(config: UiConfig) {
        serve(config);
        return render(
            <MemoryRouter initialEntries={["/login/token"]}>
                <ThemeProvider>
                    <UiConfigProvider>
                        <SessionProvider>
                            <Routes>
                                <Route path="/login" element={<LoginOrSignIn />} />
                                <Route path="/login/token" element={<TokenSignIn />} />
                            </Routes>
                        </SessionProvider>
                    </UiConfigProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );
    }

    it("shows the token form on the standalone Harness", async () => {
        openTokenRoute(DEFAULT_UI_CONFIG);

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText(translate("login.tokenInstallLabel"))).toBeInTheDocument();
    });

    it("sends the combined mode back to the account screen", async () => {
        openTokenRoute(ACCOUNT_COMBINED);

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.accountTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.queryByLabelText(translate("login.tokenInstallLabel"))).toBeNull();
    });

    it("sends the external mode back to the account screen", async () => {
        openTokenRoute(ACCOUNT);

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.accountTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.queryByLabelText(translate("login.tokenInstallLabel"))).toBeNull();
    });

    it("keeps the token form for a generic external provider", async () => {
        openTokenRoute(GENERIC_EXTERNAL);

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText(translate("login.tokenInstallLabel"))).toBeInTheDocument();
    });

    it("keeps the token form for the combined mode without pop-auth", async () => {
        openTokenRoute({ ...DEFAULT_UI_CONFIG, auth_mode: "token+external" });

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText(translate("login.tokenInstallLabel"))).toBeInTheDocument();
    });
});

describe("login mode", () => {
    it("shows the account screen and never redirects to the legacy login when pop-auth is configured", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing");
        serve(ACCOUNT);
        build();

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.accountTitle"),
            }),
        ).toBeInTheDocument();
        expect(location.assign).not.toHaveBeenCalled();
        expect(
            screen.getByRole("link", { name: translate("login.createAccount") }),
        ).toBeInTheDocument();
    });

    it("shows the token screen for a standalone Harness", async () => {
        serve(DEFAULT_UI_CONFIG);
        render(
            <MemoryRouter initialEntries={["/login"]}>
                <ThemeProvider>
                <UiConfigProvider>
                    <SessionProvider>
                        <LoginOrSignIn />
                    </SessionProvider>
                </UiConfigProvider>
            </ThemeProvider>
            </MemoryRouter>,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.queryByLabelText(/^E-mail/)).toBeNull();
    });

    it("offers no POP Atende sign-up to a generic external provider", async () => {
        serve(GENERIC_EXTERNAL);
        render(
            <MemoryRouter initialEntries={["/signup"]}>
                <ThemeProvider>
                    <UiConfigProvider>
                        <SessionProvider>
                            <App />
                        </SessionProvider>
                    </UiConfigProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText(translate("login.tokenInstallLabel"))).toBeInTheDocument();
        expect(
            screen.queryByRole("link", { name: translate("login.createAccount") }),
        ).toBeNull();
    });

    it("keeps the POP Atende sign-up when the opt-in is on, even with a legacy login URL", async () => {
        serve(ACCOUNT);
        render(
            <MemoryRouter initialEntries={["/signup"]}>
                <ThemeProvider>
                    <UiConfigProvider>
                        <SessionProvider>
                            <App />
                        </SessionProvider>
                    </UiConfigProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("login.signupTitle"),
            }),
        ).toBeInTheDocument();
    });
});
