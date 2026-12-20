import { afterEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Outlet, Route, Routes, useParams } from "react-router-dom";
import { ActiveOrganizationGate, App, LoginOrSignIn, SessionGate, TokenSignIn } from "./App";
import { getToken, setToken } from "./api/client";
import { translate } from "./i18n";
import { SessionProvider } from "./session/Session";
import type { HumanAuth } from "./session/human";
import { FakeServer, apiError } from "./testing/server";
import { stubLocation } from "./testing/location";
import { DEFAULT_UI_CONFIG, type UiConfig } from "./ui/config";
import { ThemeProvider } from "./ui/theme";
import { UiConfigProvider } from "./ui/UiConfigProvider";
import {
    createExtensionRegistry,
    ExtensionProvider,
    type ExtensionRegistry,
} from "./extensions/registry";
import { createDirectoryExtension } from "./extensions/directory";

vi.mock("./components/shell/Shell", async () => {
    const { ConsoleModeProvider } = await import("./components/shell/mode");
    return {
        Shell: ({ children }: { children: ReactNode }) => (
            <ConsoleModeProvider>{children}</ConsoleModeProvider>
        ),
    };
});

const EXTERNAL: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    login_url: "https://identity.example.com/sign-in",
    return_param: "return_to",
};

const GENERIC_EXTERNAL: UiConfig = {
    ...EXTERNAL,
    auth_mode: "external",
};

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

function prepareTokenSession(): void {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({
            token: "poph_token",
            scope: "org",
            orgs: [],
            kind: "token",
            role: null,
            level: "admin",
            user: null,
        }),
    );
}

function buildFullApp(
    path: string,
    registry: ExtensionRegistry | undefined,
    humanSession = true,
) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <UiConfigProvider>
                    <ExtensionProvider
                        registry={registry}
                        humanSession={humanSession}
                    >
                        <SessionProvider>
                            <App />
                        </SessionProvider>
                    </ExtensionProvider>
                </UiConfigProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function probeRegistry(): ExtensionRegistry {
    return createExtensionRegistry()
        .route({
            path: "/orgs/:orgId/extensions/probe",
            element: <p>extension probe</p>,
        })
        .companyTab({
            id: "extension-users",
            label: "Users",
            element: <p>extension company tab</p>,
            adminOnly: false,
        })
        .build();
}

const ORG = {
    id: "org_1",
    name: "Old Market",
    slug: "old-market",
    status: "active",
    version: 1,
    created_at: 1700000000,
    updated_at: 1700000000,
    config: {},
};

function serveApp(config: UiConfig): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", "/v1/auth/refresh", {
            status: 401,
            body: { error: "invalid authentication" },
        })
        .install();
}

function humanAuth(roles: string[] = ["admin"]): HumanAuth {
    return {
        access_token: "human_access",
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_admin",
            email: "admin@example.com",
            display_name: "Admin",
            organizations: [
                { org_id: ORG.id, name: ORG.name, roles },
            ],
        },
    };
}

function serveHumanApp(
    config: UiConfig,
    roles: string[] = ["admin"],
): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("POST", "/v1/auth/refresh", {
            status: 200,
            body: humanAuth(roles),
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: [ORG], next_cursor: null },
        })
        .install();
}

const DIRECTORY_SNAPSHOT = {
    organization_id: "org_1",
    members: [
        {
            id: "usr_admin",
            name: "Alice Admin",
            email: "alice@example.com",
            roles: ["admin"],
            status: "active",
            version: "1",
        },
        {
            id: "usr_bob",
            name: "Bob Lima",
            email: "bob@example.com",
            roles: ["operator"],
            status: "active",
            version: "1",
        },
    ],
    invitations: [],
};

const TEAM_SNAPSHOT = {
    people: [
        { id: "usr_admin", name: "Alice Admin" },
        { id: "usr_bob", name: "Bob Lima" },
    ],
};

const DEPARTMENT_PAGE = {
    items: [
        {
            id: "dep_1",
            org_id: "org_1",
            name: "Reception",
            description: "First contact",
            status: "active",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        },
    ],
    next_cursor: null,
};

function serveDirectoryApp(
    config: UiConfig,
    roles: string[] = ["admin"],
): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("POST", "/v1/auth/refresh", {
            status: 200,
            body: humanAuth(roles),
        })
        .respond("GET", "/v1/directory/members", {
            status: 200,
            body: DIRECTORY_SNAPSHOT,
        })
        .respond("GET", "/v1/directory/team", {
            status: 200,
            body: TEAM_SNAPSHOT,
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments/dep_1/invites", {
            status: 200,
            body: { invites: [] },
        })
        .respond("GET", "/admin/v1/orgs/org_1/members", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: DEPARTMENT_PAGE,
        })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: [ORG], next_cursor: null },
        })
        .install();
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

    it("keeps the token form for the combined mode without the account mode", async () => {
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
    it("shows the account screen and never redirects to the legacy login when the account mode is configured", async () => {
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

    it("offers no sign-up to a generic external provider", async () => {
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

    it("keeps the sign-up when the opt-in is on, even with a legacy login URL", async () => {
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

describe("console extensions", () => {
    it("does not mount an extension route until the runtime config resolves", async () => {
        prepareTokenSession();
        let release: () => void = () => undefined;
        const pending = new Promise<void>((resolve) => {
            release = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => {
                await pending;
                return {
                    ok: true,
                    json: async () => ({ ...DEFAULT_UI_CONFIG, pop_auth: true }),
                };
            }),
        );

        buildFullApp("/orgs/org_1/extensions/probe", probeRegistry(), true);

        expect(screen.queryByText("extension probe")).toBeNull();
        expect(screen.queryByText(translate("companies.emptyTitle"))).toBeNull();

        act(() => {
            release();
        });

        expect(await screen.findByText("extension probe")).toBeInTheDocument();
    });

    it("falls back to the missing-route behavior for a direct extension link when the flag is off", async () => {
        prepareTokenSession();
        serve({ ...DEFAULT_UI_CONFIG, auth_mode: "token", pop_auth: false });

        buildFullApp("/orgs/org_1/extensions/probe", probeRegistry(), true);

        expect(
            await screen.findByText(translate("companies.emptyTitle")),
        ).toBeInTheDocument();
        expect(screen.queryByText("extension probe")).toBeNull();
    });

    it("keeps a token-only session without any directory UI when pop_auth is on", async () => {
        prepareTokenSession();
        serveDirectoryApp({ ...DEFAULT_UI_CONFIG, auth_mode: "token", pop_auth: true });

        buildFullApp(
            "/orgs/org_1/empresa",
            createDirectoryExtension("en-US"),
            false,
        );

        expect(
            await screen.findByRole("tab", { name: translate("company.tabData") }),
        ).toBeInTheDocument();
        expect(
            screen.queryByRole("tab", { name: translate("directoryCompany.tabLabel") }),
        ).toBeNull();
        expect(screen.queryByText(translate("directoryCompany.title"))).toBeNull();
    });

    it("sends a token-only session out of the Users deep link", async () => {
        prepareTokenSession();
        serveDirectoryApp({ ...DEFAULT_UI_CONFIG, auth_mode: "token", pop_auth: true });

        buildFullApp(
            "/orgs/org_1/usuarios",
            createDirectoryExtension("en-US"),
            false,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("home.pageTitle"),
            }),
        ).toBeInTheDocument();
        expect(screen.queryByText(translate("directoryCompany.title"))).toBeNull();
        expect(screen.queryByText("Alice Admin")).toBeNull();
    });

    it("keeps the directory out of a human session while pop_auth is off", async () => {
        serveDirectoryApp(
            { ...DEFAULT_UI_CONFIG, auth_mode: "external", pop_auth: false },
            ["admin"],
        );

        buildFullApp(
            "/orgs/org_1/empresa",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("tab", { name: translate("company.tabData") }),
        ).toBeInTheDocument();
        expect(
            screen.queryByRole("tab", { name: translate("directoryCompany.tabLabel") }),
        ).toBeNull();
        expect(screen.queryByText(translate("directoryCompany.title"))).toBeNull();
    });

    it("keeps the Users tab out of the company screen for a human admin", async () => {
        serveHumanApp({ ...DEFAULT_UI_CONFIG, auth_mode: "external", pop_auth: true });

        buildFullApp(
            "/orgs/org_1/empresa/dados",
            createDirectoryExtension("en-US"),
            true,
        );

        const tabs = await screen.findAllByRole("tab");
        expect(tabs.map((tab) => tab.textContent)).toEqual([
            translate("company.tabData"),
            translate("company.tabAi"),
            translate("company.tabAccess"),
            translate("company.tabMcp"),
            translate("company.tabBackup"),
        ]);
    });

    it("opens the Users screen by deep link for a human admin", async () => {
        serveDirectoryApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });

        buildFullApp(
            "/orgs/org_1/usuarios",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("shell.navTeam"),
            }),
        ).toBeInTheDocument();
        expect(await screen.findByText("Alice Admin")).toBeInTheDocument();
        expect(await screen.findByText("Bob Lima")).toBeInTheDocument();
    });

    it("sends the company users path to the Users screen for a human admin", async () => {
        serveDirectoryApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });

        buildFullApp(
            "/orgs/org_1/empresa/users",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("shell.navTeam"),
            }),
        ).toBeInTheDocument();
        expect(await screen.findByText("Alice Admin")).toBeInTheDocument();
    });

    it("sends the users path alias to the Users screen for a human admin", async () => {
        serveDirectoryApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });

        buildFullApp(
            "/orgs/org_1/users",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("shell.navTeam"),
            }),
        ).toBeInTheDocument();
        expect(await screen.findByText("Alice Admin")).toBeInTheDocument();
    });

    it("sends the legacy team routes to the departments screen", async () => {
        serveDirectoryApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });

        const legacy = buildFullApp(
            "/orgs/org_1/equipe",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("shell.navDepartments"),
            }),
        ).toBeInTheDocument();
        legacy.unmount();

        serveDirectoryApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });
        buildFullApp(
            "/orgs/org_1/structure",
            createDirectoryExtension("en-US"),
            true,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("shell.navDepartments"),
            }),
        ).toBeInTheDocument();
    });

    it("renders the public invitation route without a session", async () => {
        window.history.replaceState(null, "", "/invite#invite_secret");
        const server = serveApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: true,
        });
        server.respond("POST", "/v1/directory/invitations/preview", {
            status: 200,
            body: {
                invitation: {
                    organization: { id: "org_ext", name: "Aurora Clinic" },
                    role: "admin",
                    expires_at: "2030-01-01T12:00:00Z",
                    email: "p***@example.com",
                },
            },
        });

        buildFullApp(
            "/invite",
            createDirectoryExtension("en-US"),
            false,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "You were invited to Aurora Clinic",
            }),
        ).toBeInTheDocument();
        expect(window.location.hash).toBe("");
        expect(
            screen.queryByRole("heading", {
                level: 1,
                name: translate("login.tokenScreenTitle"),
            }),
        ).toBeNull();
    });

    it("shows the disabled invitation screen when pop_auth is off", async () => {
        window.history.replaceState(null, "", "/invite#invite_secret");
        const server = serveApp({
            ...DEFAULT_UI_CONFIG,
            auth_mode: "external",
            pop_auth: false,
        });
        server.respond(
            "POST",
            "/v1/directory/invitations/preview",
            apiError(404, "invitation_disabled", "invitations are disabled"),
        );

        buildFullApp(
            "/invite",
            createDirectoryExtension("en-US"),
            false,
        );

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: translate("directoryAccept.disabledTitle"),
            }),
        ).toBeInTheDocument();
    });

    it("renders the department picker in the Team drawer slot for a human manager", async () => {
        serveDirectoryApp(
            { ...DEFAULT_UI_CONFIG, auth_mode: "external", pop_auth: true },
            ["manager"],
        );

        buildFullApp(
            "/orgs/org_1/departamentos",
            createDirectoryExtension("en-US"),
            true,
        );

        const user = userEvent.setup();
        const edit = await screen.findByRole("button", {
            name: translate("team.editDepartment"),
        });
        await user.click(edit);

        expect(
            await screen.findByText(
                translate("directoryTeam.sectionTitle"),
            ),
        ).toBeInTheDocument();
        expect(await screen.findByText("Alice Admin")).toBeInTheDocument();
    });
});

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";

function gateJwt(tenantId: string): string {
    const payload = window
        .btoa(JSON.stringify({ org_id: tenantId, sub: "usr_1", sid: "ses_1" }))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

const GATE_TOKEN_A = gateJwt(TENANT_A);

const GATE_HARNESS_A = {
    id: "org_1",
    name: "Alpha",
    slug: "alpha",
    status: "active",
    version: 1,
    created_at: 1700000000,
    updated_at: 1700000000,
    config: {},
    external_tenant_id: TENANT_A,
};

const GATE_HARNESS_B = {
    ...GATE_HARNESS_A,
    id: "org_2",
    name: "Beta",
    slug: "beta",
    external_tenant_id: TENANT_B,
};

function gateTenantAuth(token: string) {
    return {
        access_token: token,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: [
                { org_id: TENANT_A, name: "Alpha", roles: ["owner"] },
                { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
            ],
        },
    };
}

function prepareGateHuman(orgs: (typeof GATE_HARNESS_A)[]) {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({
            scope: "org",
            orgs,
            kind: "human",
            role: "owner",
            level: "admin",
            user: gateTenantAuth(GATE_TOKEN_A).user,
        }),
    );
    window.sessionStorage.setItem("poph-console.activeTenant", TENANT_A);
}

function serveGate(orgs: (typeof GATE_HARNESS_A)[]) {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: DEFAULT_UI_CONFIG })
        .respond("POST", "/v1/auth/refresh", {
            status: 200,
            body: gateTenantAuth(GATE_TOKEN_A),
        })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: orgs, next_cursor: null },
        })
        .install();
}

function HomeProbe() {
    const { orgId = "" } = useParams();
    return <p>{`home ${orgId}`}</p>;
}

function buildGate(path: string) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <UiConfigProvider>
                    <SessionProvider>
                        <ActiveOrganizationGate>
                            <p>screen content</p>
                        </ActiveOrganizationGate>
                        <Routes>
                            <Route path="/orgs/:orgId/inicio" element={<HomeProbe />} />
                        </Routes>
                    </SessionProvider>
                </UiConfigProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

describe("active organization gate", () => {
    it("redirects a stale organization address to the active home before rendering", async () => {
        prepareGateHuman([GATE_HARNESS_A]);
        serveGate([GATE_HARNESS_A]);
        buildGate("/orgs/org_2/inicio");

        expect(screen.queryByText("screen content")).toBeNull();

        expect(await screen.findByText("home org_1")).toBeInTheDocument();
        expect(screen.getByText("screen content")).toBeInTheDocument();
    });

    it("renders the screen on the active organization", async () => {
        prepareGateHuman([GATE_HARNESS_A]);
        serveGate([GATE_HARNESS_A]);
        buildGate("/orgs/org_1/inicio");

        expect(await screen.findByText("screen content")).toBeInTheDocument();
    });

    it("leaves token sessions on any organization address", async () => {
        prepareTokenSession();
        serve(DEFAULT_UI_CONFIG);
        buildGate("/orgs/org_2/inicio");

        expect(await screen.findByText("screen content")).toBeInTheDocument();
    });

    it("leaves platform identities that list several organizations unaffected", async () => {
        prepareGateHuman([GATE_HARNESS_A, GATE_HARNESS_B]);
        serveGate([GATE_HARNESS_A, GATE_HARNESS_B]);
        buildGate("/orgs/org_2/inicio");

        expect(await screen.findByText("screen content")).toBeInTheDocument();
    });
});
