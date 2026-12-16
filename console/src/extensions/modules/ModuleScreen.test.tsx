import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import { setLocale } from "../../i18n";
import { FakeServer } from "../../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig, type UiModuleConfig } from "../../ui/config";
import { ThemeProvider } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import {
    ModuleError,
    type LoadedModule,
    type ModuleAssistantAskFn,
    type ModuleHost,
} from "./contract";
import { ModuleProvider } from "./ModuleProvider";
import { ModuleScreen, moduleNavigateTarget, modulePathBelowRoute } from "./ModuleScreen";

const ORG = "org_route_1";
const OTHER_ORG = "org_route_2";
const SECRET_TOKEN = "secret-session-token-value";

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

function session(): TestSession {
    return {
        token: SECRET_TOKEN,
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

function json(body: unknown, status = 200): { status: number; body: unknown; headers: Record<string, string> } {
    return { status, body, headers: { "content-type": "application/json" } };
}

function capabilityBody(orgId: string): Record<string, unknown> {
    return { org_id: orgId, status: "enabled", abi: 1, features: ["items.read"] };
}

function baseServer(config: UiConfig = CONFIG): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", json(config))
        .respond("GET", "/_sample-mod/manifest.json", json({
            abi: 1,
            entry: "/_sample-mod/assets/entry-abc.js",
            build_id: "build_1",
        }))
        .respond("GET", "/v1/sample-mod/capabilities", json(capabilityBody(ORG)))
        .respond("GET", "/v1/sample-mod/items", json({ items: ["one"] }));
}

type Captured = {
    hosts: ModuleHost[];
    unmounts: number;
};

function recordingModule(captured: Captured): LoadedModule {
    return {
        mount: vi.fn((element: HTMLElement, host: ModuleHost) => {
            captured.hosts.push(host);
            element.textContent = host.path;
            return {
                update: vi.fn((nextHost: ModuleHost) => {
                    captured.hosts.push(nextHost);
                    element.textContent = nextHost.path;
                }),
                unmount: vi.fn(() => {
                    captured.unmounts += 1;
                }),
            };
        }),
    };
}

function renderScreen(
    loader: (entry: string, assetsPrefix: string) => Promise<LoadedModule>,
    config: UiConfig = CONFIG,
    entryPath = `/orgs/${ORG}/samples/deep/item?view=full`,
    assistantAsk?: ModuleAssistantAskFn,
) {
    return render(
        <UiConfigProvider initialConfig={config}>
            <ThemeProvider>
                <MemoryRouter initialEntries={[entryPath]}>
                    <ModuleProvider orgId={ORG} moduleLoader={loader} assistantAsk={assistantAsk}>
                        <Routes>
                            <Route
                                path="/orgs/:orgId/samples/*"
                                element={<ModuleScreen moduleId="sample-mod" />}
                            />
                        </Routes>
                    </ModuleProvider>
                </MemoryRouter>
            </ThemeProvider>
        </UiConfigProvider>,
    );
}

function reachableStrings(value: unknown, seen: Set<object>): string[] {
    if (typeof value === "string") return [value];
    if (typeof value !== "object" || value === null || seen.has(value)) return [];
    seen.add(value);
    return Object.values(value).flatMap((entry) => reachableStrings(entry, seen));
}

function expectTokenUnreachable(host: ModuleHost): void {
    expect(Object.keys(host).sort()).toEqual([
        "locale",
        "navigate",
        "openCase",
        "orgId",
        "path",
        "request",
        "search",
        "theme",
    ]);
    const strings = reachableStrings(
        { ...host, navigate: undefined, openCase: undefined, request: undefined },
        new Set(),
    );
    expect(strings.some((entry) => entry.includes(SECRET_TOKEN))).toBe(false);
    expect(JSON.stringify(host)).not.toContain(SECRET_TOKEN);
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
    vi.unstubAllGlobals();
});

describe("module path helpers", () => {
    it("derives the path below the module route", () => {
        expect(modulePathBelowRoute(`/orgs/${ORG}/samples`, ORG, "samples")).toBe("/");
        expect(modulePathBelowRoute(`/orgs/${ORG}/samples/`, ORG, "samples")).toBe("/");
        expect(modulePathBelowRoute(`/orgs/${ORG}/samples/a/b`, ORG, "samples")).toBe("/a/b");
        expect(modulePathBelowRoute(`/orgs/${ORG}/other/a`, ORG, "samples")).toBe("/");
    });

    it("refuses navigate targets outside the module route", () => {
        expect(moduleNavigateTarget(ORG, "samples", "/x?y=1")).toBe(
            `/orgs/${ORG}/samples/x?y=1`,
        );
        for (const to of ["https://evil.example/x", "//evil.example/x", "/../escape", "x"]) {
            expect(() => moduleNavigateTarget(ORG, "samples", to)).toThrowError(
                new ModuleError("path_denied"),
            );
        }
    });
});

describe("ModuleScreen lifecycle", () => {
    it("mounts with the below-route path and updates on navigation", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        baseServer().install();
        renderScreen(loader);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const first = captured.hosts[0] as ModuleHost;
        expect(first.orgId).toBe(ORG);
        expect(first.locale).toBe("en-US");
        expect(first.path).toBe("/deep/item");
        expect(first.search).toBe("?view=full");
        expectTokenUnreachable(first);

        await act(async () => {
            first.navigate("/other?mode=edit");
        });
        await waitFor(() =>
            expect((captured.hosts[captured.hosts.length - 1] as ModuleHost).path).toBe("/other"),
        );
        const latest = captured.hosts[captured.hosts.length - 1] as ModuleHost;
        expect(latest.search).toBe("?mode=edit");
        expectTokenUnreachable(latest);
    });

    it("unmounts the module on teardown", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        baseServer().install();
        const view = renderScreen(loader);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        view.unmount();
        expect(captured.unmounts).toBeGreaterThan(0);
    });

    it("serves requests through the host without exposing the bearer", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        const server = baseServer().install();
        renderScreen(loader);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const host = captured.hosts[0] as ModuleHost;
        const result = await host.request({ method: "GET", path: "/v1/sample-mod/items" });
        expect(result.status).toBe(200);
        expect(result.body).toEqual({ items: ["one"] });
        expect(JSON.stringify(result)).not.toContain(SECRET_TOKEN);
        const call = server.callsFor("GET", "/v1/sample-mod/items")[0];
        expect(call?.headers["authorization"]).toBe(`Bearer ${SECRET_TOKEN}`);
        await expect(
            host.request({ method: "GET", path: "/v1/sample-mod/../auth/me" }),
        ).rejects.toEqual(new ModuleError("path_denied"));
    });

    it("shows a typed mount error and recovers on retry", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        let calls = 0;
        const loader = vi.fn(async (): Promise<LoadedModule> => {
            calls += 1;
            if (calls === 1) {
                return {
                    mount: () => {
                        throw new Error("boom");
                    },
                };
            }
            return recordingModule(captured);
        });
        baseServer().install();
        renderScreen(loader);
        await screen.findByText("This module could not be opened. Try again later.");
        expect(document.querySelector("[data-module-state='mount-error']")).not.toBeNull();
        await userEvent.setup().click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
    });

    it("shows the unavailable state with retry when the manifest fails", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json({ code: "down" }, 503))
            .install();
        renderScreen(loader);
        await screen.findByText("This module is not available for this organization.");
        expect(document.querySelector("[data-module-state='unavailable']")).not.toBeNull();
        const before = server.callsFor("GET", "/_sample-mod/manifest.json").length;
        await userEvent.setup().click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() =>
            expect(server.callsFor("GET", "/_sample-mod/manifest.json").length).toBeGreaterThan(before),
        );
    });

    it("shows the denied state after a failed tenant re-probe", async () => {
        state.refreshForTab = vi.fn(async (): Promise<string | null> => SECRET_TOKEN);
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("GET", "/_sample-mod/manifest.json", json({
                abi: 1,
                entry: "/_sample-mod/assets/entry-abc.js",
                build_id: "build_1",
            }))
            .respond("GET", "/v1/sample-mod/capabilities", json(capabilityBody(OTHER_ORG)))
            .install();
        renderScreen(loader);
        await screen.findByText(
            "You do not have access to this module in this organization.",
        );
        expect(document.querySelector("[data-module-state='denied']")).not.toBeNull();
        expect(captured.hosts).toHaveLength(0);
    });

    it("shows the disabled state outside account login mode", async () => {
        const tokenConfig: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            auth_mode: "token",
            pop_auth: false,
            modules: [MODULE],
        };
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        const server = baseServer(tokenConfig).install();
        renderScreen(loader, tokenConfig);
        await screen.findByText("This module is not enabled in this installation.");
        expect(document.querySelector("[data-module-state='disabled']")).not.toBeNull();
        expect(server.callsFor("GET", "/_sample-mod/manifest.json")).toHaveLength(0);
        expect(captured.hosts).toHaveLength(0);
    });

    it("rejects a foreign navigate target from the mounted module", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        baseServer().install();
        renderScreen(loader);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const host = captured.hosts[0] as ModuleHost;
        expect(() => host.navigate("https://evil.example/x")).toThrowError(
            new ModuleError("path_denied"),
        );
    });

    it("omits the assistant channel when the shell provides none", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        baseServer().install();
        renderScreen(loader);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const host = captured.hosts[0] as ModuleHost;
        expect(host.assistant).toBeUndefined();
        expect(Object.keys(host)).not.toContain("assistant");
    });

    it("answers a module question through the assistant channel", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        const assistantAsk = vi.fn(async (_prompt: string, _signal?: AbortSignal) => {
            return "the answer";
        });
        baseServer().install();
        renderScreen(loader, CONFIG, `/orgs/${ORG}/samples/deep/item?view=full`, assistantAsk);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const host = captured.hosts[0] as ModuleHost;
        expect(Object.keys(host).sort()).toEqual([
            "assistant",
            "locale",
            "navigate",
            "openCase",
            "orgId",
            "path",
            "request",
            "search",
            "theme",
        ]);
        await expect(host.assistant?.ask("the question")).resolves.toEqual({
            status: "ok",
            text: "the answer",
        });
        expect(assistantAsk.mock.calls[0]?.[0]).toBe("the question");
        expect(JSON.stringify(host)).not.toContain(SECRET_TOKEN);
    });

    it("resolves a typed unavailable result when the assistant channel fails", async () => {
        const captured: Captured = { hosts: [], unmounts: 0 };
        const loader = vi.fn(async () => recordingModule(captured));
        const assistantAsk = vi.fn(async (_prompt: string, _signal?: AbortSignal) => {
            throw new Error("boom");
        });
        baseServer().install();
        renderScreen(loader, CONFIG, `/orgs/${ORG}/samples/deep/item?view=full`, assistantAsk);
        await waitFor(() => expect(captured.hosts.length).toBeGreaterThan(0));
        const host = captured.hosts[0] as ModuleHost;
        await expect(host.assistant?.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_error",
        });
    });
});
