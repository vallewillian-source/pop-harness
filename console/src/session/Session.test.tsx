import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { setLocale, translate } from "../i18n";
import { SessionProvider, useSession } from "./Session";
import { ThemeProvider } from "../ui/theme";
import { FakeServer } from "../testing/server";
import { TokenLogin } from "../screens/auth/TokenLogin";

const ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
];

function humanAuth(role = "operator") {
    return {
        access_token: "human_access",
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: [{ org_id: "org_1", name: "Old Market", roles: [role] }],
        },
    };
}

function storedHuman(role: string) {
    return {
        scope: "org",
        orgs: ORGS,
        kind: "human",
        role,
        level: role === "admin" ? "admin" : "operator",
        user: humanAuth(role).user,
    };
}

function Probe() {
    const { session, booting, role, level, canAdmin, canWrite, reloadOrgs } = useSession();
    return (
        <>
            <output data-testid="probe">
                {booting
                    ? "booting"
                    : session === null
                      ? "none"
                      : `${session.kind}:${role ?? "none"}:${level}:${
                            canAdmin ? "admin" : "limited"
                        }:${canWrite ? "write" : "read"}`}
            </output>
            <button type="button" onClick={() => void reloadOrgs().catch(() => {})}>
                reload orgs
            </button>
        </>
    );
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/login"]}>
            <ThemeProvider>
                <SessionProvider>
                <Probe />
                <Routes>
                    <Route path="/login" element={<TokenLogin />} />
                </Routes>
            </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en-US");
});

describe("human session", () => {
    it("refreshes on boot and restores the session without storing the access token", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify(storedHuman("operator")),
        );
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 200, body: humanAuth() })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(1);
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.headers["authorization"]).toBe(
            "Bearer human_access",
        );
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.token).toBeUndefined();
    });

    it("a 401 on a call refreshes the access token and repeats the call before signing out", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify(storedHuman("operator")),
        );
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 200, body: humanAuth() })
            .respond("GET", "/admin/v1/orgs", () => {
                orgCalls += 1;
                if (orgCalls === 2) {
                    return { status: 401, body: { error: "unauthorized" } };
                }
                return { status: 200, body: { items: ORGS, next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));

        await waitFor(() => expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(3));
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(2);
        expect(screen.getByTestId("probe")).toHaveTextContent("human:operator:write:limited:write");
    });

    it("signs out with the session-ended notice when the refresh also fails", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify(storedHuman("operator")),
        );
        let refreshes = 0;
        let orgCalls = 0;
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                if (refreshes === 1) {
                    return { status: 200, body: humanAuth() };
                }
                return { status: 401, body: { error: "invalid authentication" } };
            })
            .respond("GET", "/admin/v1/orgs", () => {
                orgCalls += 1;
                if (orgCalls === 1) {
                    return { status: 200, body: { items: ORGS, next_cursor: null } };
                }
                return { status: 401, body: { error: "unauthorized" } };
            })
            .install();
        build();

        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));

        expect(await screen.findByText(translate("login.expiredBody"))).toBeInTheDocument();
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });
});
