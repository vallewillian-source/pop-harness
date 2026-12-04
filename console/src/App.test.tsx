import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { SessionGate } from "./App";
import { getToken, setToken } from "./api/client";
import { Login } from "./screens/Login";
import { SessionProvider } from "./session/Session";
import { FakeServer } from "./testing/server";
import { stubLocation } from "./testing/location";
import { DEFAULT_UI_CONFIG, type UiConfig } from "./ui/config";
import { UiConfigProvider } from "./ui/UiConfigProvider";

const EXTERNAL: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    login_url: "https://identity.example.com/sign-in",
    return_param: "return_to",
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
                        <Route path="/login" element={<Login />} />
                    </Routes>
                </SessionProvider>
            </UiConfigProvider>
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

    it("keeps the built-in login when no external login is configured", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/agents?tab=routing");
        serve(DEFAULT_UI_CONFIG);
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "POP Harness Console" }),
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
            await screen.findByText(
                "The external login did not return a valid session. Sign in again.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Session ended")).toBeNull();
        expect(screen.queryByText("agent list")).toBeNull();
        expect(location.hash).toBe("");
        expect(location.assign).not.toHaveBeenCalled();
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(1);
        expect(getToken()).toBeNull();
    });
});

describe("Login with an external login", () => {
    it("offers the external login and goes to the configured address", async () => {
        const location = stubLocation("https://console.example.com/login");
        serve(EXTERNAL);
        render(
            <MemoryRouter initialEntries={["/login"]}>
                <UiConfigProvider>
                    <SessionProvider>
                        <Login />
                    </SessionProvider>
                </UiConfigProvider>
            </MemoryRouter>,
        );

        await userEvent.click(
            await screen.findByRole("button", { name: "Continue in the external login" }),
        );

        expect(location.assign).toHaveBeenCalledWith(
            "https://identity.example.com/sign-in?return_to=https%3A%2F%2Fconsole.example.com%2Flogin",
        );
    });
});
