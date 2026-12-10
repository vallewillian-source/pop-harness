import { MemoryRouter, Route, Routes } from "react-router-dom";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../api/client";
import { AssistantDockContext, type AssistantDock } from "../components/shell/assistantDock";
import { AppSidebarRail } from "../components/shell/AppSidebarRail";
import { ConsoleModeProvider } from "../components/shell/mode";
import { GuardChangesProvider } from "../components/GuardChanges";
import { setLocale } from "../i18n";
import { ThemeProvider } from "../ui/theme";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../ui/config";
import { UiConfigProvider } from "../ui/UiConfigProvider";
import { FakeServer } from "../testing/server";
import {
    createExtensionRegistry,
    type ExtensionRegistry,
} from "./registry";
import {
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
const OTHER_ORG = "org_2";
const HUMAN_TOKEN = "human_token";
const FLOW_TOKEN = "flow_token";
const ENTRY = "/_pop-flow/assets/entry-abc.js";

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
}));

vi.mock("../session/Session", () => ({
    useSession: () => ({
        session: state.session,
        canAdmin: state.canAdmin,
        signOut: () => undefined,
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
    orgId = ORG,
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
        .respond("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`, json(capability()));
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
                                />
                            </PopFlowProvider>
                        </GuardChangesProvider>
                    </ConsoleModeProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function renderRoute(
    _server: FakeServer,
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
        ? render(tree)
        : render(<AssistantDockContext.Provider value={dock}>{tree}</AssistantDockContext.Provider>);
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

beforeEach(() => {
    setLocale("en-US");
    state.session = { ...session(), token: HUMAN_TOKEN };
    state.canAdmin = true;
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

        const capabilityCall = server.callsFor("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`);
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
                `/v1/pop-flow/orgs/${ORG}/capabilities`,
                json(capability(ORG, "disabled", null)),
            )
            .install();
        renderRail(server);

        await waitFor(() => {
            expect(server.callsFor("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`)).toHaveLength(1);
        });
        expect(screen.queryByRole("link", { name: "POP Flow" })).toBeNull();
    });

    it("stops at an incompatible manifest before exchanging credentials", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest(2)))
            .respond("POST", "/v1/auth/flow-access", json({ access_token: FLOW_TOKEN, expires_in: 60 }))
            .respond("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`, json(capability()))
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
                `/v1/pop-flow/orgs/${ORG}/capabilities`,
                json(capability(ORG, "enabled", 2)),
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
        expect(host?.orgId).toBe(ORG);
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

        const release = host?.botSlot?.claim();
        expect(close).toHaveBeenCalledTimes(1);
        release?.();
        expect(show).toHaveBeenCalledTimes(1);

        view.unmount();
        expect(module.unmount).toHaveBeenCalledTimes(1);
    });

    it("re-probes the capability and clears the previous organization token", async () => {
        let exchanges = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_pop-flow/manifest.json", json(manifest()))
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                return json({ access_token: `flow_${exchanges}`, expires_in: 60 });
            })
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${ORG}/capabilities`,
                json(capability(ORG)),
            )
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${OTHER_ORG}/capabilities`,
                json(capability(OTHER_ORG)),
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
            expect(server.callsFor("GET", `/v1/pop-flow/orgs/${OTHER_ORG}/capabilities`)).toHaveLength(1);
        });
        const other = server.callsFor("GET", `/v1/pop-flow/orgs/${OTHER_ORG}/capabilities`);
        expect(other[0]?.headers["authorization"]).toBe("Bearer flow_2");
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
            .respond("GET", `/v1/pop-flow/orgs/${ORG}/flows`, json({ version: 1, flows: [] }))
            .install();
        await ready(server);

        const response = await captured?.request({
            method: "GET",
            path: `/orgs/${ORG}/flows`,
        });
        expect(response).toEqual({ status: 200, body: { version: 1, flows: [] } });
        const sent = server.callsFor("GET", `/v1/pop-flow/orgs/${ORG}/flows`);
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
            captured?.request({ method: "GET", path: `/orgs/${OTHER_ORG}/flows` }),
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
                return json({ access_token: `flow_${exchanges}`, expires_in: 60 });
            })
            .respond("GET", `/v1/pop-flow/orgs/${ORG}/capabilities`, json(capability()))
            .respond("GET", `/v1/pop-flow/orgs/${ORG}/retry`, () => {
                attempts += 1;
                return attempts === 1
                    ? { status: 401, body: { code: "unauthorized" }, headers: { "content-type": "application/json" } }
                    : json({ ok: true });
            })
            .install();
        await ready(server);

        const response = await captured?.request({
            method: "GET",
            path: `/orgs/${ORG}/retry`,
        });
        expect(response?.status).toBe(200);
        expect(exchanges).toBe(2);
        const sent = server.callsFor("GET", `/v1/pop-flow/orgs/${ORG}/retry`);
        expect(sent[0]?.headers["authorization"]).toBe("Bearer flow_1");
        expect(sent[1]?.headers["authorization"]).toBe("Bearer flow_2");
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
});

describe("POP Flow status fallback", () => {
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
