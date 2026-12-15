import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig, type UiModuleConfig } from "../../ui/config";
import { ThemeProvider } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { ModuleError } from "./contract";
import { ModuleProvider, useModules, type ModuleContextValue } from "./ModuleProvider";

const ORG = "org_1";
const OTHER_ORG = "org_2";
const HUMAN_TOKEN = "human_token";

const MODULE: UiModuleConfig = {
    id: "sample-mod",
    route: "samples",
    label: { "en-US": "Samples" },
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

function session(orgs: TestSession["orgs"]): TestSession {
    return {
        token: HUMAN_TOKEN,
        scope: "org",
        orgs,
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

function orgEntry(id: string): TestSession["orgs"][number] {
    return { id, name: id, slug: id, status: "active", version: 1 };
}

function json(body: unknown, status = 200): { status: number; body: unknown; headers: Record<string, string> } {
    return { status, body, headers: { "content-type": "application/json" } };
}

function manifestBody(): Record<string, unknown> {
    return { abi: 1, entry: "/_sample-mod/assets/entry-abc.js", build_id: "build_1" };
}

function capabilityBody(orgId: string, status = "enabled", abi: number | null = 1): Record<string, unknown> {
    return {
        org_id: orgId,
        status,
        abi,
        features: status === "enabled" ? ["items.read"] : [],
    };
}

const captured: { value: ModuleContextValue | null } = { value: null };

function Probe() {
    const value = useModules();
    captured.value = value;
    const discovery = value.getDiscovery("sample-mod");
    return (
        <p data-testid="discovery">
            {discovery === null
                ? "none"
                : `${discovery.status}:${discovery.reason ?? ""}:${discovery.entry ?? ""}`}
        </p>
    );
}

function renderProvider(config: UiConfig = CONFIG, orgId = ORG) {
    captured.value = null;
    return render(
        <UiConfigProvider initialConfig={config}>
            <ThemeProvider>
                <MemoryRouter>
                    <ModuleProvider orgId={orgId}>
                        <Probe />
                    </ModuleProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function baseServer(config: UiConfig = CONFIG): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", json(config))
        .respond("GET", "/_sample-mod/manifest.json", json(manifestBody()))
        .respond("GET", "/v1/sample-mod/capabilities", (call) =>
            call.headers["authorization"] === `Bearer ${HUMAN_TOKEN}`
                ? json(capabilityBody(ORG))
                : json(capabilityBody(OTHER_ORG)),
        );
}

beforeEach(() => {
    state.session = session([orgEntry(ORG), orgEntry(OTHER_ORG)]);
    state.refreshForTab = null;
    setToken(HUMAN_TOKEN);
});

afterEach(() => {
    cleanup();
    setToken(null);
    vi.unstubAllGlobals();
});

describe("ModuleProvider discovery", () => {
    it("becomes ready when manifest and capabilities agree", async () => {
        const server = baseServer().install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent(
                "ready::/_sample-mod/assets/entry-abc.js",
            ),
        );
        expect(server.callsFor("GET", "/_sample-mod/manifest.json")).toHaveLength(1);
        expect(
            server.callsFor("GET", "/v1/sample-mod/capabilities")[0]?.headers["authorization"],
        ).toBe(`Bearer ${HUMAN_TOKEN}`);
    });

    it("marks the module unavailable when the manifest fetch fails", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json({ code: "down" }, 503))
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent(
                "unavailable:manifest_unavailable:",
            ),
        );
    });

    it("marks the module unavailable when the manifest entry is invalid", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond(
                "GET",
                "/_sample-mod/manifest.json",
                json({ abi: 1, entry: "/_other/assets/entry.js", build_id: "b1" }),
            )
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("unavailable:invalid_entry:"),
        );
    });

    it("marks the module unavailable on a capabilities abi mismatch", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json(manifestBody()))
            .respond("GET", "/v1/sample-mod/capabilities", json(capabilityBody(ORG, "enabled", 2)))
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent(
                "unavailable:incompatible_abi:",
            ),
        );
    });

    it("surfaces a disabled capability as disabled", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json(manifestBody()))
            .respond(
                "GET",
                "/v1/sample-mod/capabilities",
                json(capabilityBody(ORG, "disabled")),
            )
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("disabled:disabled:"),
        );
    });

    it("re-probes once after refresh and denies a persistent other-org capability", async () => {
        const refreshForTab = vi.fn(async (): Promise<string | null> => HUMAN_TOKEN);
        state.refreshForTab = refreshForTab;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json(manifestBody()))
            .respond("GET", "/v1/sample-mod/capabilities", json(capabilityBody(OTHER_ORG)))
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("denied:TENANT_MISMATCH:"),
        );
        expect(refreshForTab).toHaveBeenCalledTimes(1);
        expect(server.callsFor("GET", "/v1/sample-mod/capabilities")).toHaveLength(2);
    });

    it("becomes ready when the refresh yields a token for the route org", async () => {
        state.refreshForTab = vi.fn(async (): Promise<string | null> => {
            setToken(HUMAN_TOKEN);
            return HUMAN_TOKEN;
        });
        setToken("stale_token");
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json(manifestBody()))
            .respond("GET", "/v1/sample-mod/capabilities", (call) =>
                call.headers["authorization"] === `Bearer ${HUMAN_TOKEN}`
                    ? json(capabilityBody(ORG))
                    : json(capabilityBody(OTHER_ORG)),
            )
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("ready::"),
        );
    });

    it("stays disabled and inert outside account login mode", async () => {
        const tokenConfig: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            auth_mode: "token",
            pop_auth: false,
            modules: [MODULE],
        };
        const server = baseServer(tokenConfig).install();
        renderProvider(tokenConfig);
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("disabled::"),
        );
        expect(server.callsFor("GET", "/_sample-mod/manifest.json")).toHaveLength(0);
        expect(server.callsFor("GET", "/v1/sample-mod/capabilities")).toHaveLength(0);
    });

    it("stays disabled for a non-member session", async () => {
        state.session = session([orgEntry(OTHER_ORG)]);
        const server = baseServer().install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("disabled::"),
        );
        expect(server.callsFor("GET", "/_sample-mod/manifest.json")).toHaveLength(0);
    });

    it("is inert when no modules are configured", async () => {
        const emptyConfig: UiConfig = { ...CONFIG, modules: [] };
        const server = baseServer(emptyConfig).install();
        renderProvider(emptyConfig);
        await waitFor(() => expect(captured.value).not.toBeNull());
        expect(captured.value?.getDiscovery("sample-mod")).toBeNull();
        expect(captured.value?.enabled).toBe(false);
        expect(server.calls).toHaveLength(1);
        expect(server.calls[0]?.url).toContain("/admin/v1/ui-config");
    });

    it("refuses requests while disabled and for unknown modules", async () => {
        const tokenConfig: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            auth_mode: "token",
            pop_auth: false,
            modules: [MODULE],
        };
        baseServer(tokenConfig).install();
        renderProvider(tokenConfig);
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("disabled::"),
        );
        await expect(
            captured.value?.request("sample-mod", {
                method: "GET",
                path: "/v1/sample-mod/items",
            }),
        ).rejects.toEqual(new ModuleError("disabled"));
        await expect(
            captured.value?.request("unknown-mod", {
                method: "GET",
                path: "/v1/sample-mod/items",
            }),
        ).rejects.toEqual(new ModuleError("unknown_module"));
    });

    it("forwards requests with the session bearer once ready", async () => {
        const server = baseServer()
            .respond("GET", "/v1/sample-mod/items", json({ items: [] }, 200))
            .install();
        renderProvider();
        await waitFor(() =>
            expect(screen.getByTestId("discovery")).toHaveTextContent("ready::"),
        );
        const result = await captured.value?.request("sample-mod", {
            method: "GET",
            path: "/v1/sample-mod/items",
        });
        expect(result?.status).toBe(200);
        const call = server.callsFor("GET", "/v1/sample-mod/items")[0];
        expect(call?.headers["authorization"]).toBe(`Bearer ${HUMAN_TOKEN}`);
    });
});
