import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { translate } from "../../i18n";
import { SessionProvider } from "../../session/Session";
import { GuardChangesProvider } from "../GuardChanges";
import { ThemeProvider } from "../../ui/theme";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { FakeServer } from "../../testing/server";
import { Shell } from "./Shell";

const orgEvents = vi.hoisted(() => ({
    current: {
        events: [] as {
            id: number;
            kind: string;
            conversationId: string | null;
            data: Record<string, unknown>;
        }[],
        lastEventId: null as number | null,
        unreadTotal: 0,
    },
}));

vi.mock("../../hooks/useOrgEvents", () => ({
    useOrgEvents: () => ({
        events: orgEvents.current.events,
        lastEventId: orgEvents.current.lastEventId,
        unread: {},
        unreadTotal: orgEvents.current.unreadTotal,
        status: "open",
        error: null,
        resetUnread: () => undefined,
        seedUnread: () => undefined,
    }),
}));

const KEY_SESSION = "poph-console.sessao";
const ORGS = [{ id: "org_1", name: "Old Shop", slug: "old-shop", status: "active" }];
const ORG = ORGS[0];
const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};

function prepareSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({ token: "pophg_test", scope: "global", orgs: ORGS }),
    );
}

function server() {
    return new FakeServer()
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
            status: 200,
            body: { departments: [] },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/admin/v1/orgs/org_1/knowledge", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/products", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .install();
}

function tree(path: string) {
    return (
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Shell>
                            <p>Screen content</p>
                        </Shell>
                    </GuardChangesProvider>
                </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>
    );
}

beforeEach(() => {
    window.localStorage.setItem("poph-console.rail", "expanded");
    orgEvents.current = { events: [], lastEventId: null, unreadTotal: 0 };
});

afterEach(() => {
    window.sessionStorage.removeItem(KEY_SESSION);
    window.sessionStorage.removeItem("poph-console.activeTenant");
    window.sessionStorage.removeItem("poph-console.orgNotice");
    window.localStorage.removeItem("poph-console.rail");
    vi.unstubAllGlobals();
});

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";

function jwt(tenantId: string): string {
    const payload = window
        .btoa(JSON.stringify({ org_id: tenantId, sub: "usr_1", sid: "ses_1" }))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

const TOKEN_A = jwt(TENANT_A);

const HARNESS_A = {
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

function tenantAuth(token: string) {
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

function prepareHumanSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({
            scope: "org",
            orgs: [HARNESS_A],
            kind: "human",
            role: "owner",
            level: "admin",
            user: tenantAuth(TOKEN_A).user,
        }),
    );
    window.sessionStorage.setItem("poph-console.activeTenant", TENANT_A);
}

function serverHumanRefused() {
    return new FakeServer()
        .respond("POST", "/v1/auth/refresh", { status: 200, body: tenantAuth(TOKEN_A) })
        .respond("POST", "/v1/auth/switch-org", {
            status: 403,
            body: { code: "forbidden", message: "not a member" },
        })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: [HARNESS_A], next_cursor: null },
        })
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
            status: 200,
            body: { departments: [] },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: HARNESS_A })
        .respond("GET", "/admin/v1/orgs/org_1/knowledge", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/products", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .install();
}

describe("console shell footer", () => {
    it.each(["/orgs/org_1", "/orgs/org_1/inicio", "/orgs/org_1/channels"])(
        "shows no version or demo footer on %s",
        (path) => {
            prepareSession();
            server();
            const view = render(tree(path));

            expect(screen.getByText("Screen content")).toBeInTheDocument();
            expect(view.container.querySelector("footer")).toBeNull();
            expect(screen.queryByText(/Demo environment/)).toBeNull();
        },
    );
});

describe("organization feedback banner", () => {
    it("shows the access-ended notice once and dismisses it", async () => {
        const user = userEvent.setup();
        prepareSession();
        server();
        window.sessionStorage.setItem("poph-console.orgNotice", "access-ended");
        render(tree("/orgs/org_1/inicio"));

        const message = translate("navigation.orgNoticeAccessEnded", {
            name: "Old Shop",
        });
        expect(await screen.findByText(message)).toBeInTheDocument();
        expect(screen.getByRole("alert")).toHaveTextContent(message);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBeNull();

        await user.click(
            screen.getByRole("button", { name: translate("navigation.orgFeedbackClose") }),
        );
        expect(screen.queryByText(message)).toBeNull();
    });

    it("shows the refused switch message and keeps the current organization", async () => {
        const user = userEvent.setup();
        prepareHumanSession();
        serverHumanRefused();
        render(tree("/orgs/org_1/inicio"));

        const trigger = await screen.findByRole("button", {
            name: "Switch company: Alpha",
        });
        await user.click(trigger);
        await user.click(await screen.findByRole("menuitem", { name: "Beta" }));

        expect(
            await screen.findByText(translate("navigation.orgSwitchNotMember")),
        ).toBeInTheDocument();
        expect(screen.getByRole("alert")).toHaveTextContent(
            translate("navigation.orgSwitchNotMember"),
        );
        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        ).toBeInTheDocument();
    });
});

describe("configured modules in the shell", () => {
    const MODULE_CONFIG: UiConfig = {
        ...DEFAULT_UI_CONFIG,
        auth_mode: "external",
        pop_auth: true,
        modules: [
            {
                id: "sample-mod",
                route: "samples",
                label: { "en-US": "Samples" },
                icon: "grid",
                assets: "/_sample-mod/",
                api: "/v1/sample-mod/",
                credential: "session",
            },
        ],
    };

    function serverWithModule(): FakeServer {
        return new FakeServer()
            .respond("GET", "/admin/v1/ui-config", {
                status: 200,
                body: MODULE_CONFIG,
            })
            .respond("POST", "/v1/auth/refresh", { status: 200, body: tenantAuth(TOKEN_A) })
            .respond("GET", "/_sample-mod/manifest.json", {
                status: 200,
                body: { abi: 1, entry: "/_sample-mod/assets/entry-abc.js", build_id: "build_1" },
                headers: { "content-type": "application/json" },
            })
            .respond("GET", "/v1/sample-mod/capabilities", {
                status: 200,
                body: { org_id: "org_1", status: "enabled", abi: 1, features: [] },
                headers: { "content-type": "application/json" },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_A], next_cursor: null },
            })
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/agents", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
                status: 200,
                body: { departments: [] },
            })
            .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: HARNESS_A })
            .respond("GET", "/admin/v1/orgs/org_1/knowledge", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/products", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .install();
    }

    function treeWithConfig(path: string) {
        return (
            <MemoryRouter initialEntries={[path]}>
                <ThemeProvider>
                    <UiConfigProvider initialConfig={MODULE_CONFIG}>
                        <SessionProvider>
                            <GuardChangesProvider>
                                <Shell>
                                    <p>Screen content</p>
                                </Shell>
                            </GuardChangesProvider>
                        </SessionProvider>
                    </UiConfigProvider>
                </ThemeProvider>
            </MemoryRouter>
        );
    }

    it("shows the ready module in the rail through the mounted provider", async () => {
        prepareHumanSession();
        const server = serverWithModule();
        render(treeWithConfig("/orgs/org_1/inicio"));

        await waitFor(
            () =>
                expect(
                    screen.getByRole("link", { name: "Samples" }),
                ).toBeInTheDocument(),
            { timeout: 5000 },
        );
        expect(screen.getByRole("link", { name: "Samples" })).toHaveAttribute(
            "href",
            "/orgs/org_1/samples",
        );
        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect(server.callsFor("GET", "/_sample-mod/manifest.json")).toHaveLength(1);
        expect(server.callsFor("GET", "/v1/sample-mod/capabilities")).toHaveLength(1);
    });
});

describe("console shell department menu", () => {
    it("includes a structure department in the rail without counter data", async () => {
        prepareSession();
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/conversations?limit=1", {
                status: 200,
                body: {
                    items: [],
                    next_cursor: null,
                    counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/agents", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: {
                    items: [
                        {
                            id: "dep_reception",
                            org_id: "org_1",
                            name: "Reception",
                            description: "",
                            status: "active",
                            version: 1,
                            created_at: 1,
                            updated_at: 1,
                        },
                        {
                            id: "dep_sales",
                            org_id: "org_1",
                            name: "Sales",
                            description: "",
                            status: "active",
                            version: 1,
                            created_at: 1,
                            updated_at: 1,
                        },
                    ],
                    next_cursor: null,
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
                status: 200,
                body: {
                    departments: [{ department_id: "dep_reception", open: 3, unread: 2 }],
                },
            })
            .respond("GET", "/admin/v1/orgs/org_1/integrations", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
            .install();

        render(tree("/orgs/org_1/inbox"));

        const reception = await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() => expect(reception).toHaveTextContent("2"));
        const sales = await screen.findByRole("link", { name: /^Sales/ });
        expect(sales).toHaveAttribute("href", "/orgs/org_1/inbox?department=dep_sales");
        expect(sales.querySelector(".poph-navrail__count")).toBeNull();
        expect(sales.querySelector(".poph-navrail__activity")).toBeNull();
    });
});
