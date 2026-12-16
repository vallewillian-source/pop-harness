import { useMemo, type ReactElement } from "react";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import { setLocale, translate } from "../../i18n";
import { FakeServer, apiError } from "../../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig, type UiModuleConfig } from "../../ui/config";
import { ThemeProvider } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { createExtensionRegistry, registerUiModuleExtensions } from "../registry";
import { ModuleError, type LoadedModule, type ModuleHost } from "./contract";
import { ModuleProvider } from "./ModuleProvider";
import { createOpenCase } from "./openCase";

const ORG = "org_route_1";
const SECRET_TOKEN = "secret-session-token-value";

const MODULE: UiModuleConfig = {
    id: "sample-mod",
    route: "samples",
    label: { "en-US": "Samples", "pt-BR": "Amostras" },
    icon: "grid",
    assets: "/_sample-mod/",
    api: "/v1/sample-mod/",
    credential: "session",
};

const CONFIG: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    auth_mode: "external",
    pop_auth: true,
    modules: [MODULE],
};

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
    refreshForTab: null as null | (() => Promise<string | null>),
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: state.session,
        refreshForTab: state.refreshForTab ?? undefined,
    }),
}));

function session(): TestSession {
    return {
        token: SECRET_TOKEN,
        scope: "org",
        orgs: [{ id: ORG, name: "Alpha", slug: "alpha", status: "active", version: 1 }],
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

function json(body: unknown, status = 200): { status: number; body: unknown; headers: Record<string, string> } {
    return { status, body, headers: { "content-type": "application/json" } };
}

function readyServer(config: UiConfig = CONFIG): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", json(config))
        .respond("GET", "/_sample-mod/manifest.json", json({
            abi: 1,
            entry: "/_sample-mod/assets/entry-abc.js",
            build_id: "build_1",
        }))
        .respond("GET", "/v1/sample-mod/capabilities", json({
            org_id: ORG,
            status: "enabled",
            abi: 1,
            features: ["items.read"],
        }));
}

type Captured = {
    hosts: ModuleHost[];
};

function recordingModule(captured: Captured): LoadedModule {
    return {
        mount: vi.fn((element: HTMLElement, host: ModuleHost) => {
            captured.hosts.push(host);
            element.textContent = `mounted:${host.path}`;
            return {
                update: vi.fn((nextHost: ModuleHost) => {
                    captured.hosts.push(nextHost);
                    element.textContent = `mounted:${nextHost.path}`;
                }),
                unmount: vi.fn(),
            };
        }),
    };
}

function LocationProbe() {
    const location = useLocation();
    return <p data-testid="location">{`${location.pathname}${location.search}`}</p>;
}

function Harness({
    config,
    loader,
}: {
    config: UiConfig;
    loader: (entry: string, assetsPrefix: string) => Promise<LoadedModule>;
}) {
    const navigate = useNavigate();
    const openCase = useMemo(() => createOpenCase(ORG, navigate), [navigate]);
    const registry = useMemo(
        () => registerUiModuleExtensions(createExtensionRegistry(), config.modules).build(),
        [config.modules],
    );
    return (
        <ModuleProvider orgId={ORG} moduleLoader={loader} openCase={openCase}>
            <Routes>
                {registry.routes.map((route) => (
                    <Route
                        key={route.path}
                        path={route.path}
                        element={route.element as ReactElement}
                    />
                ))}
            </Routes>
            <LocationProbe />
        </ModuleProvider>
    );
}

function renderModule(
    loader: (entry: string, assetsPrefix: string) => Promise<LoadedModule>,
    config: UiConfig = CONFIG,
    entryPath = `/orgs/${ORG}/samples/deep?view=full`,
) {
    return render(
        <UiConfigProvider initialConfig={config}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[entryPath]}>
                    <Harness config={config} loader={loader} />
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

beforeEach(() => {
    state.session = session();
    state.refreshForTab = null;
    setToken(SECRET_TOKEN);
    setLocale("en-US");
});

afterEach(() => {
    cleanup();
    setToken(null);
    setLocale("en-US");
    vi.unstubAllGlobals();
});

describe("registerUiModuleExtensions", () => {
    it("registers the module base and below routes", () => {
        const registry = registerUiModuleExtensions(createExtensionRegistry(), [MODULE]).build();

        expect(registry.routes.map((route) => route.path)).toEqual([
            `/orgs/:orgId/${MODULE.route}`,
            `/orgs/:orgId/${MODULE.route}/*`,
        ]);
        expect(registry.routes.every((route) => route.keepActive === true)).toBe(true);
    });

    it("registers nothing when no module is configured", () => {
        const registry = registerUiModuleExtensions(createExtensionRegistry(), []).build();

        expect(registry.routes).toEqual([]);
    });

    it("ignores a second module on the same route instead of throwing", () => {
        const duplicate: UiModuleConfig = { ...MODULE, id: "other-mod" };
        const registry = registerUiModuleExtensions(
            createExtensionRegistry(),
            [MODULE, duplicate],
        ).build();

        expect(registry.routes.map((route) => route.path)).toEqual([
            `/orgs/:orgId/${MODULE.route}`,
            `/orgs/:orgId/${MODULE.route}/*`,
        ]);
    });
});

describe("registered module route", () => {
    it("mounts the ready module below its route", async () => {
        const captured: Captured = { hosts: [] };
        const loader = vi.fn(async () => recordingModule(captured));
        readyServer().install();
        renderModule(loader);

        expect(await screen.findByText("mounted:/deep")).toBeInTheDocument();
        const host = captured.hosts[0] as ModuleHost;
        expect(host.orgId).toBe(ORG);
        expect(host.path).toBe("/deep");
        expect(host.search).toBe("?view=full");
    });

    it("renders the localized disabled state outside account mode", async () => {
        setLocale("pt-BR");
        const tokenConfig: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            auth_mode: "token",
            pop_auth: false,
            modules: [MODULE],
        };
        const captured: Captured = { hosts: [] };
        const loader = vi.fn(async () => recordingModule(captured));
        readyServer(tokenConfig).install();
        renderModule(loader, tokenConfig, `/orgs/${ORG}/samples`);

        expect(
            await screen.findByText(translate("navigation.moduleDisabled")),
        ).toBeInTheDocument();
        expect(document.querySelector("[data-module-state='disabled']")).not.toBeNull();
        expect(loader).not.toHaveBeenCalled();
        expect(captured.hosts).toHaveLength(0);
    });

    it("navigates through host.openCase to the case conversation", async () => {
        const captured: Captured = { hosts: [] };
        const loader = vi.fn(async () => recordingModule(captured));
        readyServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/cases/case_1`,
                json({ id: "case_1", conversation_id: "conv_9" }),
            )
            .install();
        renderModule(loader);

        expect(await screen.findByText("mounted:/deep")).toBeInTheDocument();
        const host = captured.hosts[0] as ModuleHost;
        await act(async () => {
            await host.openCase("case_1");
        });

        await waitFor(() =>
            expect(screen.getByTestId("location")).toHaveTextContent(
                `/orgs/${ORG}/inbox/conv_9`,
            ),
        );
    });

    it("surfaces a typed openCase failure through the host without navigating", async () => {
        const captured: Captured = { hosts: [] };
        const loader = vi.fn(async () => recordingModule(captured));
        const server = readyServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/cases/case_404`,
                apiError(404, "not_found", "case not found", null),
            )
            .install();
        renderModule(loader);

        expect(await screen.findByText("mounted:/deep")).toBeInTheDocument();
        const host = captured.hosts[0] as ModuleHost;
        await expect(host.openCase("case_404")).rejects.toEqual(
            new ModuleError("case_not_found", 404),
        );
        expect(screen.getByTestId("location")).toHaveTextContent(
            `/orgs/${ORG}/samples/deep?view=full`,
        );
        expect(
            server.callsFor("GET", `/admin/v1/orgs/${ORG}/cases/case_404`),
        ).toHaveLength(1);
    });
});
