import { MemoryRouter, Route, Routes, useNavigate } from "react-router-dom";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../api/client";
import { AssistantDockContext, type AssistantDock } from "../components/shell/assistantDock";
import { AppSidebarRail } from "../components/shell/AppSidebarRail";
import { FocusModeProvider } from "../components/shell/focusMode";
import { ConsoleModeProvider } from "../components/shell/mode";
import { GuardChangesProvider } from "../components/GuardChanges";
import { setLocale } from "../i18n";
import { ThemeProvider } from "../ui/theme";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../ui/config";
import { UiConfigProvider } from "../ui/UiConfigProvider";
import { FakeServer, textStream } from "../testing/server";
import {
    createExtensionRegistry,
    type ExtensionRegistry,
} from "./registry";
import { ModuleProvider } from "./modules/ModuleProvider";
import type { ModuleAssistantAskFn } from "./modules/contract";
import {
    loadPopFlowCapabilities,
    loadPopFlowModule,
    parsePopFlowManifest,
    popFlowPath,
    popFlowRouteFromLocation,
    PopFlowProvider,
    PopFlowScreen,
    registerPopFlowExtension,
    usePopFlow,
    type LoadedPopFlowModule,
    type PopFlowContextValue,
    type PopFlowHost,
    type PopFlowModuleHandle,
} from "./popFlow";

const ORG = "org_1";
const TENANT = "org_auth_1";
const OTHER_ORG = "org_2";
const OTHER_TENANT = "org_auth_2";
const HUMAN_TOKEN = "human_token";
const FLOW_TOKEN = flowToken(TENANT);
const ENTRY = "/_pop-flow/assets/entry-abc.js";

function flowToken(tenant: string): string {
    const payload = window
        .btoa(JSON.stringify({ org_id: tenant, sub: "usr_owner", sid: "ses_1" }))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

type TestSession = {
    token: string;
    scope: "global" | "org";
    orgs: { id: string; name: string; slug: string; status: string; version: number }[];
    kind: "human" | "token";
    role: "owner" | "admin" | null;
    level: "admin" | "write" | "read";
    user: { id: string; email: string; display_name: string; organizations: unknown[] } | null;
};

const state = vi.hoisted(() => ({
    session: null as TestSession | null,
    canAdmin: true,
    refreshForTab: null as null | (() => Promise<string | null>),
}));

vi.mock("../session/Session", () => ({
    useSession: () => ({
        session: state.session,
        canAdmin: state.canAdmin,
        signOut: () => undefined,
        refreshForTab: state.refreshForTab ?? undefined,
    }),
}));

const CONFIG: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    auth_mode: "external",
    pop_auth: true,
    pop_flow: true,
};

function session(): TestSession {
    return {
        token: HUMAN_TOKEN,
        scope: "org",
        orgs: [
            { id: ORG, name: "Alpha", slug: "alpha", status: "active", version: 1 },
            { id: OTHER_ORG, name: "Beta", slug: "beta", status: "active", version: 1 },
        ],
        kind: "human",
        role: "owner",
        level: "admin",
        user: {
            id: "usr_owner",
            email: "owner@example.com",
            display_name: "Owner",
            organizations: [],
        },
    };
}

function manifest(abi = 1): Record<string, unknown> {
    return { abi, entry: ENTRY, build_id: "build_1" };
}

function capability(
    orgId = TENANT,
    status: "enabled" | "disabled" | "denied" | "unavailable" = "enabled",
    abi: number | null = 1,
): Record<string, unknown> {
    return { org_id: orgId, status, abi, features: status === "enabled" ? ["authoring"] : [] };
}

function json(body: unknown, status = 200): {
    status: number;
    body: unknown;
    headers: Record<string, string>;
} {
    return { status, body, headers: { "content-type": "application/json" } };
}

function defaultServer(): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", json(CONFIG))
        .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
        .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
        .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()));
}

function renderProvider(
    _server: FakeServer,
    config: UiConfig = CONFIG,
    moduleLoader?: (entry: string) => Promise<LoadedPopFlowModule>,
    orgId = ORG,
) {
    return render(
        <UiConfigProvider initialConfig={config}>
            <ThemeProvider>
                <MemoryRouter>
                    <PopFlowProvider orgId={orgId} moduleLoader={moduleLoader}>
                        <StatusProbe />
                    </PopFlowProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function StatusProbe() {
    const flow = usePopFlow();
    return <p data-testid="status">{`${flow.status}:${flow.reason ?? ""}`}</p>;
}

function renderRail(_server: FakeServer, config: UiConfig = CONFIG) {
    return render(
        <UiConfigProvider initialConfig={config}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[`/orgs/${ORG}/inicio`]}>
                    <ConsoleModeProvider>
                        <GuardChangesProvider>
                            <PopFlowProvider orgId={ORG}>
                                <AppSidebarRail
                                    orgId={ORG}
                                    counts={{ agents: 0, knowledge: 0, channels: 0 }}
                                    onOpenShortcuts={() => undefined}
                                    onOrgSwitchError={() => undefined}
                                />
                            </PopFlowProvider>
                        </GuardChangesProvider>
                    </ConsoleModeProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function routeTree(
    moduleLoader: (entry: string) => Promise<LoadedPopFlowModule>,
    path: string,
    dock: AssistantDock | null = null,
) {
    const tree = (
        <UiConfigProvider initialConfig={CONFIG}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[path]}>
                    <PopFlowProvider orgId={ORG} moduleLoader={moduleLoader}>
                        <Routes>
                            <Route path="/orgs/:orgId/flows" element={<PopFlowScreen />} />
                            <Route path="/orgs/:orgId/flows/*" element={<PopFlowScreen />} />
                        </Routes>
                    </PopFlowProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>
    );
    return dock === null
        ? tree
        : <AssistantDockContext.Provider value={dock}>{tree}</AssistantDockContext.Provider>;
}

function renderRoute(
    _server: FakeServer,
    moduleLoader: (entry: string) => Promise<LoadedPopFlowModule>,
    path: string,
    dock: AssistantDock | null = null,
) {
    return render(routeTree(moduleLoader, path, dock));
}

function renderRouteWithAssistant(
    moduleLoader: (entry: string) => Promise<LoadedPopFlowModule>,
    path: string,
    assistantAsk: ModuleAssistantAskFn,
) {
    return render(
        <UiConfigProvider initialConfig={CONFIG}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[path]}>
                    <ModuleProvider orgId={ORG} assistantAsk={assistantAsk}>
                        <PopFlowProvider orgId={ORG} moduleLoader={moduleLoader}>
                            <Routes>
                                <Route
                                    path={popFlowPath(ORG, { name: "catalogue" })}
                                    element={<PopFlowScreen />}
                                />
                                <Route
                                    path={popFlowPath(ORG, { name: "editor", draftId: "draft_1" })}
                                    element={<PopFlowScreen />}
                                />
                            </Routes>
                        </PopFlowProvider>
                    </ModuleProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function fakeModule() {
    const update = vi.fn<(nextHost: PopFlowHost) => void>();
    const unmount = vi.fn<() => void>();
    let host: PopFlowHost | null = null;
    let element: HTMLElement | null = null;
    const loader = vi.fn(async (): Promise<LoadedPopFlowModule> => ({
        mount(nextElement, nextHost) {
            element = nextElement;
            host = nextHost;
            return { update, unmount } satisfies PopFlowModuleHandle;
        },
    }));
    return {
        loader,
        update,
        unmount,
        host: () => host,
        element: () => element,
    };
}

const ASSISTANT_THREAD = {
    id: "thr_1",
    title: "Flow questions",
    status: "open",
    conversation_id: null,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_100_000,
    version: 1,
};

function sse(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

function assistantServer(): FakeServer {
    return defaultServer()
        .respond("GET", "/assistant/threads?limit=50", {
            status: 200,
            body: { items: [ASSISTANT_THREAD], next_cursor: null },
        })
        .respond("GET", `/assistant/threads/${ASSISTANT_THREAD.id}/tray`, {
            status: 200,
            body: { items: [], next_cursor: null },
        });
}

function streamReply(text: string) {
    return () => ({
        status: 200,
        headers: { "content-type": "text/event-stream" },
        stream: textStream([
            sse("message.start", {
                thread_id: ASSISTANT_THREAD.id,
                turn_id: "turn_1",
                message_id: "msg_1",
            }) +
                sse("message.text", { delta: text }) +
                sse("message.end", { turn_id: "turn_1", state: "done", reason: null }),
        ]),
    });
}

function botModule() {
    const update = vi.fn<(nextHost: PopFlowHost) => void>();
    const unmount = vi.fn<() => void>();
    const listener = vi.fn<() => void>();
    let host: PopFlowHost | null = null;
    const loader = vi.fn(async (): Promise<LoadedPopFlowModule> => ({
        mount(_element: HTMLElement, nextHost: PopFlowHost) {
            host = nextHost;
            nextHost.botSlot?.onOpenRequested?.(listener);
            return { update, unmount } satisfies PopFlowModuleHandle;
        },
    }));
    return {
        loader,
        update,
        unmount,
        host: () => host,
        listener,
    };
}

function focusModule() {
    const update = vi.fn<(nextHost: PopFlowHost) => void>();
    const unmount = vi.fn<() => void>();
    let host: PopFlowHost | null = null;
    let release: (() => void) | null = null;
    const loader = vi.fn(async (): Promise<LoadedPopFlowModule> => ({
        mount(_element: HTMLElement, nextHost: PopFlowHost) {
            host = nextHost;
            release = nextHost.focusMode?.claim() ?? null;
            return { update, unmount } satisfies PopFlowModuleHandle;
        },
    }));
    return {
        loader,
        update,
        unmount,
        host: () => host,
        release: () => release,
    };
}

function LeaveRoute() {
    const navigate = useNavigate();
    return (
        <button type="button" onClick={() => navigate(`/orgs/${ORG}/inicio`)}>
            Leave the editor
        </button>
    );
}

function focusTree(
    moduleLoader: (entry: string) => Promise<LoadedPopFlowModule>,
    path: string,
) {
    return (
        <UiConfigProvider initialConfig={CONFIG}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[path]}>
                    <ConsoleModeProvider>
                        <GuardChangesProvider>
                            <FocusModeProvider>
                                <PopFlowProvider orgId={ORG} moduleLoader={moduleLoader}>
                                    <AppSidebarRail
                                        orgId={ORG}
                                        counts={{ agents: 0, knowledge: 0, channels: 0 }}
                                        onOpenShortcuts={() => undefined}
                                        onOrgSwitchError={() => undefined}
                                    />
                                    <LeaveRoute />
                                    <Routes>
                                        <Route
                                            path="/orgs/:orgId/flows"
                                            element={<PopFlowScreen />}
                                        />
                                        <Route
                                            path="/orgs/:orgId/flows/*"
                                            element={<PopFlowScreen />}
                                        />
                                        <Route
                                            path="/orgs/:orgId/inicio"
                                            element={<p>Home route</p>}
                                        />
                                    </Routes>
                                </PopFlowProvider>
                            </FocusModeProvider>
                        </GuardChangesProvider>
                    </ConsoleModeProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>
    );
}

function rail() {
    return screen.getByRole("navigation", { name: "Console navigation" });
}

function expandButton() {
    return screen.getByRole("button", { name: "Expand panel" });
}

function findExpandButton() {
    return screen.queryByRole("button", { name: "Expand panel" });
}

beforeEach(() => {
    setLocale("en-US");
    state.session = { ...session(), token: HUMAN_TOKEN };
    state.canAdmin = true;
    state.refreshForTab = null;
    setToken(HUMAN_TOKEN);
    window.localStorage.clear();
    window.localStorage.setItem("poph-console.rail", "expanded");
    window.localStorage.setItem("poph-console.mode", "essential");
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    setToken(null);
    state.session = null;
});

describe("POP Flow discovery", () => {
    it("performs no POP Flow probe when the installation has the flag off", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json({ ...CONFIG, pop_flow: false }))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .install();
        renderRail(server, { ...CONFIG, pop_flow: false });

        await waitFor(() => {
            expect(server.callsFor("GET", "/admin/v1/ui-config")).toHaveLength(1);
        });
        await new Promise((resolve) => setTimeout(resolve, 20));

        expect(server.callsFor("GET", "/_pop-flow/manifest.json")).toHaveLength(0);
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(0);
        expect(server.callsFor("GET", "/v1/pop-flow/")).toHaveLength(0);
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });

    it("requires a signed-in account session before it probes", async () => {
        state.session = null;
        const server = defaultServer().install();
        renderRail(server);

        await waitFor(() => {
            expect(server.callsFor("GET", "/admin/v1/ui-config")).toHaveLength(1);
        });
        await new Promise((resolve) => setTimeout(resolve, 20));

        expect(server.callsFor("GET", "/_pop-flow/manifest.json")).toHaveLength(0);
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(0);
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });

    it("exchanges the human session, gates on capability and shows the rail item", async () => {
        const server = defaultServer().install();
        renderRail(server);

        const link = await screen.findByRole("link", { name: "POP Flow" });
        expect(link.getAttribute("href")).toBe(`/orgs/${ORG}/flows`);

        const exchange = server.callsFor("POST", "/v1/auth/flow-access");
        expect(exchange).toHaveLength(1);
        expect(exchange[0]?.headers["authorization"]).toBe(`Bearer ${HUMAN_TOKEN}`);
        expect(exchange[0]?.body).toBeUndefined();

        const capabilityCall = server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`);
        expect(capabilityCall).toHaveLength(1);
        expect(capabilityCall[0]?.headers["authorization"]).toBe(`Bearer ${FLOW_TOKEN}`);
        expect(document.body.textContent).not.toContain(FLOW_TOKEN);
        expect(server.callsFor("GET", "/_pop-flow/assets/")).toHaveLength(0);
    });

    it("keeps the rail item hidden when the tenant capability is disabled", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(capability(TENANT, "disabled", null)),
            )
            .install();
        renderRail(server);

        await waitFor(() => {
            expect(server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`)).toHaveLength(1);
        });
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });

    it("stops at an incompatible manifest before exchanging credentials", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest(2)))
            .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent(
                "unavailable:incompatible_abi",
            );
        });
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(0);
        renderRail(server);
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });

    it("contains a manifest with the wrong MIME type", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", {
                status: 200,
                text: "<html></html>",
                headers: { "content-type": "text/html" },
            })
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("unavailable:wrong_mime");
        });
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(0);
    });

    it("contains an incompatible capability ABI", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(capability(TENANT, "enabled", 2)),
            )
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent(
                "unavailable:incompatible_abi",
            );
        });
    });

    it("contains an access exchange denial without ending the Harness session", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", {
                status: 403,
                body: { code: "forbidden" },
                headers: { "content-type": "application/json" },
            })
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("unavailable:access_denied");
        });
        expect(server.callsFor("GET", "/v1/pop-flow/")).toHaveLength(0);
    });

    it("re-asserts the tab organization and retries flow-access once after a 403", async () => {
        const renewed = "human_token_2";
        state.refreshForTab = vi.fn(async () => {
            setToken(renewed);
            return renewed;
        });
        let exchanges = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                if (exchanges === 1) {
                    return json({ code: "forbidden", message: "stale organization" }, 403);
                }
                return json({ access_token: FLOW_TOKEN, expires_in: 60 });
            })
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("ready:");
        });
        expect(state.refreshForTab).toHaveBeenCalledTimes(1);
        const calls = server.callsFor("POST", "/v1/auth/flow-access");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.headers["authorization"]).toBe(`Bearer ${HUMAN_TOKEN}`);
        expect(calls[1]?.headers["authorization"]).toBe(`Bearer ${renewed}`);
    });

    it("surfaces a second flow-access 403 after the tab refresh", async () => {
        const renewed = "human_token_2";
        state.refreshForTab = vi.fn(async () => {
            setToken(renewed);
            return renewed;
        });
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () =>
                json({ code: "forbidden", message: "still denied" }, 403),
            )
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("unavailable:access_denied");
        });
        expect(state.refreshForTab).toHaveBeenCalledTimes(1);
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(2);
        expect(server.callsFor("GET", "/v1/pop-flow/")).toHaveLength(0);
    });

    it("does not retry flow-access when the tab refresh navigates to the token organization", async () => {
        state.refreshForTab = vi.fn(async () => null);
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () =>
                json({ code: "forbidden", message: "denied" }, 403),
            )
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("unavailable:access_denied");
        });
        expect(state.refreshForTab).toHaveBeenCalledTimes(1);
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(1);
    });

    it("does not run the tab refresh for a 401 from flow-access", async () => {
        state.refreshForTab = vi.fn(async () => HUMAN_TOKEN);
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () =>
                json({ code: "unauthorized", message: "expired" }, 401),
            )
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("unavailable:access_denied");
        });
        expect(state.refreshForTab).not.toHaveBeenCalled();
        expect(server.callsFor("POST", "/v1/auth/flow-access")).toHaveLength(1);
    });

    it("surfaces a tenant divergence declared by the exchange", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({
                access_token: FLOW_TOKEN,
                expires_in: 60,
                org_id: OTHER_TENANT,
            }))
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent(
                "unavailable:TENANT_MISMATCH",
            );
        });
        expect(server.callsFor("GET", "/v1/pop-flow/")).toHaveLength(0);
    });

    it("surfaces the typed tenant denial from the capability call", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({
                access_token: FLOW_TOKEN,
                expires_in: 60,
            }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(
                    { org_id: TENANT, status: "denied", error: { code: "TENANT_MISMATCH" } },
                    403,
                ),
            )
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent(
                "unavailable:TENANT_MISMATCH",
            );
        });
        expect(server.callsFor("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`)).toHaveLength(0);
    });

    it("surfaces the typed tenant denial when the capability names another tenant", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({
                access_token: FLOW_TOKEN,
                expires_in: 60,
            }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(capability(OTHER_TENANT)),
            )
            .install();
        renderProvider(server);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent(
                "unavailable:TENANT_MISMATCH",
            );
        });
    });

    it("reports TENANT_MISMATCH when the capability call names the Harness organization", async () => {
        new FakeServer()
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${ORG}/capabilities`,
                json(
                    { org_id: TENANT, status: "denied", error: { code: "TENANT_MISMATCH" } },
                    403,
                ),
            )
            .install();

        const denied = await loadPopFlowCapabilities(ORG, FLOW_TOKEN);
        expect(denied).toEqual({
            status: "denied",
            abi: null,
            features: [],
            code: "TENANT_MISMATCH",
        });
    });
});

describe("POP Flow lazy load and host ABI", () => {
    it("does not load the module until the route renders", async () => {
        const server = defaultServer().install();
        const module = fakeModule();
        renderProvider(server, CONFIG, module.loader);

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("ready:");
        });
        expect(module.loader).not.toHaveBeenCalled();
        expect(server.callsFor("GET", "/_pop-flow/assets/")).toHaveLength(0);
    });

    it("mounts the module on the deep link, updates the host and unmounts on leave", async () => {
        const server = defaultServer().install();
        const module = fakeModule();
        const close = vi.fn();
        const show = vi.fn();
        const view = renderRoute(server, module.loader, `/orgs/${ORG}/flows/draft_9?panel=test&block=blk_2`, {
            open: true,
            close,
            show,
        });

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(module.loader).toHaveBeenCalledWith(ENTRY);
        expect(module.element()).toBeInstanceOf(HTMLElement);

        const host = module.host();
        expect(host?.orgId).toBe(TENANT);
        expect(host?.locale).toBe("en-US");
        expect(host?.theme).toBe("dark");
        expect(host?.route).toEqual({
            name: "editor",
            draftId: "draft_9",
            panel: "test",
            blockId: "blk_2",
        });
        expect(host?.capabilities).toEqual({
            status: "enabled",
            abi: 1,
            features: ["authoring"],
        });
        expect(host?.request).toEqual(expect.any(Function));

        expect(close).toHaveBeenCalledTimes(1);
        const release = host?.botSlot?.claim();
        expect(close).toHaveBeenCalledTimes(2);
        release?.();
        expect(show).toHaveBeenCalledTimes(1);

        view.unmount();
        expect(module.unmount).toHaveBeenCalledTimes(1);
    });

    it("hands the spec editor fields from the URL to the module route", async () => {
        const server = defaultServer().install();
        const module = fakeModule();
        renderRoute(
            server,
            module.loader,
            `/orgs/${ORG}/flows/draft_9?view=list&node=blk_2&problems=1`,
        );

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(module.host()?.route).toEqual({
            name: "editor",
            draftId: "draft_9",
            view: "list",
            node: "blk_2",
            problems: true,
        });
    });

    it("unmounts the module and refuses requests after logout", async () => {
        const server = defaultServer().install();
        const module = fakeModule();
        const view = renderRoute(server, module.loader, `/orgs/${ORG}/flows/draft_1`);

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const host = module.host();
        const before = server["calls"].length;

        state.session = null;
        view.rerender(routeTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.unmount).toHaveBeenCalled();
        });
        expect(
            screen.getByText("POP Flow is not enabled in this installation."),
        ).toBeInTheDocument();
        await expect(
            host?.request({ method: "GET", path: `/orgs/${TENANT}/flows` }),
        ).rejects.toMatchObject({ code: "disabled" });
        expect(server["calls"]).toHaveLength(before);
    });

    it("re-probes the capability and clears the previous tenant credential", async () => {
        let exchanges = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                return json({
                    access_token: flowToken(exchanges === 1 ? TENANT : OTHER_TENANT),
                    expires_in: 60,
                });
            })
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(capability(TENANT)),
            )
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${OTHER_TENANT}/capabilities`,
                json(capability(OTHER_TENANT)),
            )
            .install();
        const view = render(
            <UiConfigProvider initialConfig={CONFIG}>
                <ThemeProvider>
                    <MemoryRouter>
                        <PopFlowProvider orgId={ORG}>
                            <StatusProbe />
                        </PopFlowProvider>
                    </MemoryRouter>
                </ThemeProvider>
            </UiConfigProvider>,
        );

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("ready:");
        });
        view.rerender(
            <UiConfigProvider initialConfig={CONFIG}>
                <ThemeProvider>
                    <MemoryRouter>
                        <PopFlowProvider orgId={OTHER_ORG}>
                            <StatusProbe />
                        </PopFlowProvider>
                    </MemoryRouter>
                </ThemeProvider>
            </UiConfigProvider>,
        );
        await waitFor(() => {
            expect(server.callsFor("GET", `/v1/pop-flow/orgs/${OTHER_TENANT}/capabilities`)).toHaveLength(1);
        });
        const other = server.callsFor("GET", `/v1/pop-flow/orgs/${OTHER_TENANT}/capabilities`);
        expect(other[0]?.headers["authorization"]).toBe(`Bearer ${flowToken(OTHER_TENANT)}`);
        expect(server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`)).toHaveLength(1);
    });
});

describe("host assistant forwarding", () => {
    it("omits the assistant member when the shell supplies no port", async () => {
        const server = defaultServer().install();
        const module = fakeModule();
        renderRoute(server, module.loader, popFlowPath(ORG, { name: "editor", draftId: "draft_1" }));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const host = module.host();
        expect(host?.assistant).toBeUndefined();
        expect(Object.keys(host ?? {}).sort()).toEqual([
            "botSlot",
            "capabilities",
            "focusMode",
            "locale",
            "navigate",
            "orgId",
            "request",
            "route",
            "theme",
        ]);
    });

    it("forwards the shell port as the assistant member and round-trips a question", async () => {
        defaultServer().install();
        const module = fakeModule();
        const assistantAsk = vi.fn(async (_prompt: string, _signal?: AbortSignal) => {
            return "the answer";
        });
        renderRouteWithAssistant(module.loader, popFlowPath(ORG, { name: "editor", draftId: "draft_1" }), assistantAsk);

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const host = module.host();
        expect(Object.keys(host ?? {})).toContain("assistant");
        await expect(host?.assistant?.ask("the question")).resolves.toEqual({
            status: "ok",
            text: "the answer",
        });
        expect(assistantAsk).toHaveBeenCalledTimes(1);
        expect(assistantAsk.mock.calls[0]?.[0]).toBe("the question");
        expect(assistantAsk.mock.calls[0]?.[1]).toBeInstanceOf(AbortSignal);
    });

    it("settles as typed unavailable when the forwarded port fails", async () => {
        defaultServer().install();
        const module = fakeModule();
        const assistantAsk = vi.fn(async () => {
            throw new Error("boom");
        });
        renderRouteWithAssistant(module.loader, popFlowPath(ORG, { name: "editor", draftId: "draft_1" }), assistantAsk);

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        await expect(module.host()?.assistant?.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_error",
        });
    });

    it("propagates a caller abort to the forwarded port signal", async () => {
        defaultServer().install();
        const module = fakeModule();
        let seenSignal: AbortSignal | undefined;
        const assistantAsk = vi.fn(
            (_prompt: string, signal?: AbortSignal) =>
                new Promise<string>((_resolve, reject) => {
                    seenSignal = signal;
                    signal?.addEventListener(
                        "abort",
                        () => reject(new DOMException("aborted", "AbortError")),
                        { once: true },
                    );
                }),
        );
        renderRouteWithAssistant(module.loader, popFlowPath(ORG, { name: "editor", draftId: "draft_1" }), assistantAsk);

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const controller = new AbortController();
        const pending = module.host()?.assistant?.ask("the question", {
            signal: controller.signal,
        });
        controller.abort();
        await expect(pending).resolves.toEqual({ status: "unavailable", reason: "aborted" });
        expect(seenSignal?.aborted).toBe(true);
    });
});

describe("POP Flow focus mode", () => {
    it("collapses the rail while the module holds the claim and restores it on release", async () => {
        defaultServer().install();
        const module = focusModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(rail()).toHaveClass("poph-navrail--collapsed");
        expect(expandButton()).toBeDisabled();
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");

        act(() => module.release()?.());

        await waitFor(() => {
            expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        });
        expect(findExpandButton()).toBeNull();
        expect(screen.getByRole("button", { name: "Collapse panel" })).toBeEnabled();
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("returns an already collapsed rail to the same collapsed state", async () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        defaultServer().install();
        const module = focusModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(rail()).toHaveClass("poph-navrail--collapsed");
        expect(expandButton()).toBeDisabled();

        act(() => module.release()?.());

        await waitFor(() => {
            expect(expandButton()).toBeEnabled();
        });
        expect(rail()).toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("collapsed");
    });

    it("keeps the rail collapsed until the last claim is released and tolerates a repeated release", async () => {
        defaultServer().install();
        const module = focusModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const first = module.release();
        let second: (() => void) | null = null;
        act(() => {
            second = module.host()?.focusMode?.claim() ?? null;
        });
        expect(second).not.toBeNull();

        act(() => {
            first?.();
            first?.();
        });
        expect(rail()).toHaveClass("poph-navrail--collapsed");

        act(() => second?.());
        await waitFor(() => {
            expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        });

        act(() => second?.());
        expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("restores the rail when the module leaves the route without releasing its claim", async () => {
        const user = userEvent.setup();
        defaultServer().install();
        const module = focusModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(rail()).toHaveClass("poph-navrail--collapsed");

        await user.click(screen.getByRole("button", { name: "Leave the editor" }));

        await waitFor(() => {
            expect(module.unmount).toHaveBeenCalledTimes(1);
        });
        await waitFor(() => {
            expect(screen.getByText("Home route")).toBeInTheDocument();
        });
        expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("leaves the rail untouched when the module never claims focus mode", async () => {
        defaultServer().install();
        const module = fakeModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(module.host()?.focusMode?.claim).toEqual(expect.any(Function));
        expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        expect(findExpandButton()).toBeNull();
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("leaves the rail untouched when the module is unavailable", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(capability(TENANT, "disabled", null)),
            )
            .install();
        const module = focusModule();
        render(focusTree(module.loader, `/orgs/${ORG}/flows/draft_1`));

        await waitFor(() => {
            expect(
                screen.getByText("POP Flow is not available for this organization."),
            ).toBeInTheDocument();
        });
        expect(module.loader).not.toHaveBeenCalled();
        expect(module.host()).toBeNull();
        expect(rail()).not.toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });
});

describe("POP Flow request callback", () => {
    let captured: PopFlowContextValue | null = null;

    function Capture() {
        const flow = usePopFlow();
        captured = flow;
        return <p data-testid="status">{`${flow.status}:${flow.reason ?? ""}`}</p>;
    }

    async function ready(server: FakeServer) {
        render(
            <UiConfigProvider initialConfig={CONFIG}>
                <ThemeProvider>
                    <MemoryRouter>
                        <PopFlowProvider orgId={ORG}>
                            <Capture />
                        </PopFlowProvider>
                    </MemoryRouter>
                </ThemeProvider>
            </UiConfigProvider>,
        );
        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("ready:");
        });
        return server;
    }

    it("injects the scoped credential into the fixed request callback", async () => {
        const server = defaultServer()
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/flows`, json({ version: 1, flows: [] }))
            .install();
        await ready(server);

        const response = await captured?.request({
            method: "GET",
            path: `/orgs/${TENANT}/flows`,
        });
        expect(response).toEqual({ status: 200, body: { version: 1, flows: [] } });
        const sent = server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/flows`);
        expect(sent[sent.length - 1]?.headers["authorization"]).toBe(`Bearer ${FLOW_TOKEN}`);
    });

    it("refuses absolute and cross-tenant paths before any network call", async () => {
        const server = defaultServer().install();
        await ready(server);
        const before = server["calls"].length;

        await expect(
            captured?.request({ method: "GET", path: "https://evil.example/flows" }),
        ).rejects.toMatchObject({ code: "path_denied" });
        await expect(
            captured?.request({ method: "GET", path: `/orgs/${OTHER_TENANT}/flows` }),
        ).rejects.toMatchObject({ code: "tenant_denied" });
        await expect(
            captured?.request({
                method: "DELETE" as "GET",
                path: `/orgs/${ORG}/flows`,
            }),
        ).rejects.toMatchObject({ code: "method_denied" });
        expect(server["calls"]).toHaveLength(before);
    });

    it("renews the scoped credential once after a 401", async () => {
        let exchanges = 0;
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                return json({ access_token: flowToken(TENANT), expires_in: 60 });
            })
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/retry`, () => {
                attempts += 1;
                return attempts === 1
                    ? { status: 401, body: { code: "unauthorized" }, headers: { "content-type": "application/json" } }
                    : json({ ok: true });
            })
            .install();
        await ready(server);

        const response = await captured?.request({
            method: "GET",
            path: `/orgs/${TENANT}/retry`,
        });
        expect(response?.status).toBe(200);
        expect(exchanges).toBe(2);
        const sent = server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/retry`);
        expect(sent[0]?.headers["authorization"]).toBe(`Bearer ${FLOW_TOKEN}`);
        expect(sent[1]?.headers["authorization"]).toBe(`Bearer ${FLOW_TOKEN}`);
    });

    it("refuses a renewed credential scoped to a different tenant", async () => {
        let exchanges = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                return json({
                    access_token: flowToken(exchanges === 1 ? TENANT : OTHER_TENANT),
                    expires_in: 60,
                });
            })
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/retry`, {
                status: 401,
                body: { code: "unauthorized" },
                headers: { "content-type": "application/json" },
            })
            .install();
        await ready(server);

        await expect(
            captured?.request({ method: "GET", path: `/orgs/${TENANT}/retry` }),
        ).rejects.toMatchObject({ code: "TENANT_MISMATCH" });
        expect(exchanges).toBe(2);
        expect(server.callsFor("GET", `/v1/pop-flow/orgs/${TENANT}/retry`)).toHaveLength(1);
    });

    it("renews the tenant credential when it is close to expiry", async () => {
        let exchanges = 0;
        let issuedAt = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                issuedAt = Date.now();
                return json({ access_token: flowToken(TENANT), expires_in: 60 });
            })
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/capabilities`, json(capability()))
            .respond("GET", `/v1/pop-flow/orgs/${TENANT}/flows`, json({ version: 1, flows: [] }))
            .install();
        await ready(server);

        const clock = vi.spyOn(Date, "now").mockReturnValue(issuedAt + 55_000);
        const response = await captured?.request({
            method: "GET",
            path: `/orgs/${TENANT}/flows`,
        });
        clock.mockRestore();

        expect(response?.status).toBe(200);
        expect(exchanges).toBe(2);
    });
});

describe("POP Flow manifest and module boundary", () => {
    const origin = "https://console.example.com";

    it("canonicalizes a same-origin immutable entry", () => {
        expect(
            parsePopFlowManifest(
                { abi: 1, entry: "/_pop-flow/assets/entry-abc.js", build_id: "build_1" },
                origin,
            ),
        ).toEqual({ abi: 1, entry: "/_pop-flow/assets/entry-abc.js", build_id: "build_1" });
    });

    it("refuses remote, traversing and non-JavaScript entries", () => {
        for (const entry of [
            "https://evil.example/entry.js",
            "//evil.example/entry.js",
            "/_pop-flow/assets/../entry.js",
            "/_pop-flow/assets/%2e%2e/entry.js",
            "/_pop-flow/assets/entry.css",
            "/tmp/entry.js",
        ]) {
            expect(() =>
                parsePopFlowManifest({ abi: 1, entry, build_id: "build_1" }, origin),
            ).toThrow();
        }
    });

    it("loads only a same-origin JavaScript asset with a mount function", async () => {
        const mount = vi.fn();
        const importer = vi.fn(async () => ({ FLOW_MODULE_ABI: 1, mount }));
        const server = new FakeServer()
            .respond("GET", ENTRY, {
                status: 200,
                text: "export function mount() {}",
                headers: { "content-type": "text/javascript; charset=utf-8" },
            })
            .install();

        const module = await loadPopFlowModule(ENTRY, importer);
        expect(module.mount).toBe(mount);
        expect(importer).toHaveBeenCalledWith(ENTRY);
        expect(server.callsFor("GET", ENTRY)).toHaveLength(1);
    });

    it("contains an asset with the wrong MIME type before importing it", async () => {
        const importer = vi.fn(async () => ({ FLOW_MODULE_ABI: 1, mount: vi.fn() }));
        new FakeServer()
            .respond("GET", ENTRY, {
                status: 200,
                text: "<html></html>",
                headers: { "content-type": "text/html" },
            })
            .install();

        await expect(loadPopFlowModule(ENTRY, importer)).rejects.toMatchObject({
            code: "wrong_mime",
        });
        expect(importer).not.toHaveBeenCalled();
    });

    it("contains a module without the ABI mount", async () => {
        new FakeServer()
            .respond("GET", ENTRY, {
                status: 200,
                text: "export default 1",
                headers: { "content-type": "text/javascript" },
            })
            .install();

        await expect(loadPopFlowModule(ENTRY, async () => ({}))).rejects.toMatchObject({
            code: "invalid_module",
        });
    });

    it("refuses a remote entry before any fetch", async () => {
        const server = new FakeServer().install();
        await expect(
            loadPopFlowModule("https://evil.example/entry.js", async () => ({ mount: vi.fn() })),
        ).rejects.toMatchObject({ code: "invalid_entry" });
        expect(server["calls"]).toHaveLength(0);
    });
});

function parsePopFlowPath(path: string) {
    const url = new URL(path, "http://localhost");
    return popFlowRouteFromLocation(url.pathname, url.search, ORG);
}

function popFlowQuery(path: string): URLSearchParams {
    return new URLSearchParams(path.split("?")[1] ?? "");
}

describe("POP Flow routes", () => {
    it("registers the catalogue and nested editor routes", () => {
        const registry: ExtensionRegistry = registerPopFlowExtension(
            createExtensionRegistry(),
        ).build();
        expect(registry.routes.map((route) => route.path)).toEqual([
            "/orgs/:orgId/flows",
            "/orgs/:orgId/flows/*",
        ]);
    });

    it("maps deep links and navigation back to the canonical route", () => {
        expect(popFlowRouteFromLocation(`/orgs/${ORG}/flows`, "", ORG)).toEqual({
            name: "catalogue",
        });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows`, "?blank=1&template=welcome", ORG),
        ).toEqual({ name: "catalogue", blank: true, template: "welcome" });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?panel=test&block=blk_1", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9", panel: "test", blockId: "blk_1" });
        expect(popFlowRouteFromLocation(`/orgs/${ORG}/flows/../evil`, "", ORG)).toEqual({
            name: "catalogue",
        });
        expect(popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9?panel=nope`, "", ORG)).toEqual({
            name: "editor",
            draftId: "draft_9?panel=nope",
        });

        expect(popFlowPath(ORG, { name: "catalogue" })).toBe(`/orgs/${ORG}/flows`);
        expect(popFlowPath(ORG, { name: "catalogue", blank: true, template: "welcome" })).toBe(
            `/orgs/${ORG}/flows?blank=1&template=welcome`,
        );
        expect(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                panel: "history",
                blockId: "blk_1",
            }),
        ).toBe(`/orgs/${ORG}/flows/draft_9?panel=history&block=blk_1`);
    });

    it("reads the spec editor names and keeps the node beside a surface", () => {
        expect(
            popFlowRouteFromLocation(
                `/orgs/${ORG}/flows/draft_9`,
                "?view=list&node=blk_1&problems=1",
                ORG,
            ),
        ).toEqual({
            name: "editor",
            draftId: "draft_9",
            view: "list",
            node: "blk_1",
            problems: true,
        });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?node=blk_1", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9", node: "blk_1" });
        expect(
            popFlowRouteFromLocation(
                `/orgs/${ORG}/flows/draft_9`,
                "?describe=1&node=blk_1",
                ORG,
            ),
        ).toEqual({ name: "editor", draftId: "draft_9", node: "blk_1", describe: true });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?test=1", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9", test: true });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?generated=true", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9", generated: true });
    });

    it("ignores unknown parameters and values that name no state", () => {
        expect(
            popFlowRouteFromLocation(
                `/orgs/${ORG}/flows/draft_9`,
                "?panel=nope&foo=bar&node=blk_1",
                ORG,
            ),
        ).toEqual({ name: "editor", draftId: "draft_9", node: "blk_1" });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?view=bogus", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9" });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?view=map", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9" });
        expect(
            popFlowRouteFromLocation(`/orgs/${ORG}/flows/draft_9`, "?problems=0&test=", ORG),
        ).toEqual({ name: "editor", draftId: "draft_9" });
    });

    it("round-trips legacy-only and dual-shape editor routes", () => {
        const legacy = { name: "editor", draftId: "draft_9", panel: "test", blockId: "blk_1" } as const;
        expect(popFlowPath(ORG, legacy)).toBe(
            `/orgs/${ORG}/flows/draft_9?panel=test&block=blk_1`,
        );
        expect(parsePopFlowPath(popFlowPath(ORG, legacy))).toEqual(legacy);

        const dual = {
            name: "editor",
            draftId: "draft_9",
            panel: "problems",
            blockId: "blk_1",
            view: "list",
            node: "blk_1",
            problems: true,
        } as const;
        const dualQuery = popFlowQuery(popFlowPath(ORG, dual));
        expect(dualQuery.get("panel")).toBe("problems");
        expect(dualQuery.get("block")).toBe("blk_1");
        expect(dualQuery.get("view")).toBe("list");
        expect(dualQuery.get("node")).toBe("blk_1");
        expect(dualQuery.get("problems")).toBe("1");
        expect(parsePopFlowPath(popFlowPath(ORG, dual))).toEqual(dual);

        const step = {
            name: "editor",
            draftId: "draft_9",
            panel: "block",
            blockId: "blk_1",
            node: "blk_1",
        } as const;
        expect(parsePopFlowPath(popFlowPath(ORG, step))).toEqual(step);

        const generated = {
            name: "editor",
            draftId: "draft_9",
            panel: "publish",
            generated: true,
        } as const;
        expect(parsePopFlowPath(popFlowPath(ORG, generated))).toEqual(generated);

        const describeOnly = {
            name: "editor",
            draftId: "draft_9",
            describe: true,
        } as const;
        const describePath = popFlowPath(ORG, describeOnly);
        expect(popFlowQuery(describePath).get("describe")).toBe("1");
        expect(popFlowQuery(describePath).get("panel")).toBeNull();
        expect(parsePopFlowPath(describePath)).toEqual(describeOnly);
    });

    it("writes legacy companions for spec-only routes so older modules keep working", () => {
        const nodePath = popFlowPath(ORG, {
            name: "editor",
            draftId: "draft_9",
            node: "blk_1",
        });
        const nodeQuery = popFlowQuery(nodePath);
        expect(nodeQuery.get("panel")).toBe("block");
        expect(nodeQuery.get("block")).toBe("blk_1");
        expect(nodeQuery.get("node")).toBe("blk_1");
        expect(parsePopFlowPath(nodePath)).toEqual({
            name: "editor",
            draftId: "draft_9",
            panel: "block",
            blockId: "blk_1",
            node: "blk_1",
        });

        const problemsQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                node: "blk_1",
                problems: true,
            }),
        );
        expect(problemsQuery.get("panel")).toBe("problems");
        expect(problemsQuery.get("block")).toBe("blk_1");
        expect(problemsQuery.get("problems")).toBe("1");

        const testQuery = popFlowQuery(
            popFlowPath(ORG, { name: "editor", draftId: "draft_9", test: true }),
        );
        expect(testQuery.get("panel")).toBe("test");
        expect(testQuery.get("test")).toBe("1");

        const generatedQuery = popFlowQuery(
            popFlowPath(ORG, { name: "editor", draftId: "draft_9", generated: true }),
        );
        expect(generatedQuery.get("panel")).toBe("publish");
        expect(generatedQuery.get("generated")).toBe("1");

        const listQuery = popFlowQuery(
            popFlowPath(ORG, { name: "editor", draftId: "draft_9", view: "list" }),
        );
        expect(listQuery.get("view")).toBe("list");
        expect(listQuery.get("panel")).toBeNull();

        const mapQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                view: "map",
                node: "blk_1",
            }),
        );
        expect(mapQuery.get("view")).toBeNull();
        expect(mapQuery.get("node")).toBe("blk_1");
    });

    it("derives the legacy panel by the module surface precedence", () => {
        const describeQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                describe: true,
                generated: true,
            }),
        );
        expect(describeQuery.get("panel")).toBeNull();
        expect(describeQuery.get("describe")).toBe("1");
        expect(describeQuery.get("generated")).toBe("1");

        const generatedQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                generated: true,
                problems: true,
                test: true,
            }),
        );
        expect(generatedQuery.get("panel")).toBe("publish");

        const problemsQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                problems: true,
                test: true,
            }),
        );
        expect(problemsQuery.get("panel")).toBe("problems");

        const testQuery = popFlowQuery(
            popFlowPath(ORG, {
                name: "editor",
                draftId: "draft_9",
                test: true,
                node: "blk_1",
            }),
        );
        expect(testQuery.get("panel")).toBe("test");
        expect(testQuery.get("block")).toBe("blk_1");
    });

    it("preserves an explicit legacy panel beside a spec flag", () => {
        const route = popFlowRouteFromLocation(
            `/orgs/${ORG}/flows/draft_9`,
            "?panel=history&test=1",
            ORG,
        );
        expect(route).toEqual({
            name: "editor",
            draftId: "draft_9",
            panel: "history",
            test: true,
        });
        const query = popFlowQuery(popFlowPath(ORG, route));
        expect(query.get("panel")).toBe("history");
        expect(query.get("test")).toBe("1");
        expect(parsePopFlowPath(popFlowPath(ORG, route))).toEqual(route);
    });
});

describe("POP Flow status fallback", () => {
    it("shows the typed tenant denial instead of a silent not-enabled state", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", json({
                access_token: FLOW_TOKEN,
                expires_in: 60,
            }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT}/capabilities`,
                json(
                    { org_id: TENANT, status: "denied", error: { code: "TENANT_MISMATCH" } },
                    403,
                ),
            )
            .install();
        const module = fakeModule();
        renderRoute(server, module.loader, `/orgs/${ORG}/flows`);

        expect(
            await screen.findByText("You do not have access to POP Flow in this organization."),
        ).toBeInTheDocument();
        expect(document.querySelector('[data-pop-flow-reason="TENANT_MISMATCH"]')).not.toBeNull();
        expect(module.loader).not.toHaveBeenCalled();
    });

    it("keeps a deep link inside the shell when the service is unavailable", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", {
                status: 503,
                body: { error: { code: "MODULE_UNAVAILABLE" } },
                headers: { "content-type": "application/json" },
            })
            .install();
        renderRoute(server, fakeModule().loader, `/orgs/${ORG}/flows/draft_9`);

        expect(
            await screen.findByText("POP Flow is not available for this organization."),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });
});

describe("POP Flow bot slot", () => {
    it("closes the shell dock and notifies open listeners while on the editor route", async () => {
        const server = defaultServer().install();
        const module = botModule();
        const close = vi.fn();
        const show = vi.fn();
        const view = renderRoute(server, module.loader, `/orgs/${ORG}/flows/draft_1`, {
            open: false,
            close,
            show,
        });

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(close).not.toHaveBeenCalled();
        expect(module.listener).not.toHaveBeenCalled();

        view.rerender(
            routeTree(module.loader, `/orgs/${ORG}/flows/draft_1`, { open: true, close, show }),
        );

        await waitFor(() => {
            expect(close).toHaveBeenCalledTimes(1);
        });
        expect(module.listener).toHaveBeenCalledTimes(1);
        view.unmount();
    });

    it("leaves the shell dock alone on the catalogue route", async () => {
        const server = defaultServer().install();
        const module = botModule();
        const close = vi.fn();
        const view = renderRoute(server, module.loader, `/orgs/${ORG}/flows`, {
            open: true,
            close,
            show: vi.fn(),
        });

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        expect(close).not.toHaveBeenCalled();
        expect(module.listener).not.toHaveBeenCalled();
        view.unmount();
    });

    it("portals the assistant panel into the attached container and sends a queued prompt", async () => {
        const server = assistantServer()
            .respond(
                "POST",
                `/assistant/threads/${ASSISTANT_THREAD.id}/messages`,
                streamReply("Flow described."),
            )
            .install();
        const module = botModule();
        renderRoute(server, module.loader, `/orgs/${ORG}/flows/draft_1`);

        await waitFor(() => {
            expect(module.host()).not.toBeNull();
        });
        const container = document.createElement("div");
        document.body.appendChild(container);
        act(() => {
            module.host()?.botSlot?.attach?.(container);
        });
        expect(await within(container).findByRole("textbox")).toBeInTheDocument();
        expect(container.querySelector(".poph-assistant--inbox")).not.toBeNull();

        act(() => {
            module.host()?.botSlot?.sendPrompt?.("Describe this flow");
        });
        expect(await within(container).findByText("Flow described.")).toBeInTheDocument();
        const calls = server.callsFor(
            "POST",
            `/assistant/threads/${ASSISTANT_THREAD.id}/messages`,
        );
        expect(calls).toHaveLength(1);
        expect((calls[0]?.body as { text?: string }).text).toContain("Describe this flow");

        act(() => {
            module.host()?.botSlot?.attach?.(null);
        });
        await waitFor(() => {
            expect(within(container).queryByRole("textbox")).toBeNull();
        });
        container.remove();
    });
});
