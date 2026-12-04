import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { allowedShellNav, SHELL_NAV_ADVANCED } from "../components/shell/nav";
import { FakeServer } from "../testing/server";
import { AdminOnly, OrgAdminOnly, OrgWriteOnly } from "./gate";
import { SessionProvider } from "./Session";

const ORGS = [{ id: "org_1", name: "Old Market", slug: "old-market", status: "active" }];

function humanAuth(role: string) {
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

function prepareHuman(role: string): void {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({
            scope: "org",
            orgs: ORGS,
            kind: "human",
            role,
            level:
                role === "admin" ? "admin" : role === "viewer" ? "read" : "write",
            user: humanAuth(role).user,
        }),
    );
}

function build(path: string, role: string) {
    prepareHuman(role);
    new FakeServer()
        .respond("POST", "/v1/auth/refresh", { status: 200, body: humanAuth(role) })
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items: ORGS, next_cursor: null },
        })
        .install();
    return render(
        <MemoryRouter initialEntries={[path]}>
            <SessionProvider>
                <Routes>
                    <Route path="/" element={<p>session home</p>} />
                    <Route path="/orgs" element={<AdminOnly><p>organization list</p></AdminOnly>} />
                    <Route path="/orgs/:orgId/inicio" element={<p>organization home</p>} />
                    <Route
                        path="/orgs/:orgId/diagnostico"
                        element={
                            <OrgAdminOnly>
                                <p>diagnostics</p>
                            </OrgAdminOnly>
                        }
                    />
                    <Route
                        path="/orgs/:orgId/agents/new"
                        element={
                            <OrgWriteOnly>
                                <p>new agent</p>
                            </OrgWriteOnly>
                        }
                    />
                </Routes>
            </SessionProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
});

describe("administrative gates", () => {
    it("keeps the organization list away from an operator", async () => {
        build("/orgs", "operator");

        expect(await screen.findByText("session home")).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
    });

    it("lets an administrator reach the organization list", async () => {
        build("/orgs", "admin");

        expect(await screen.findByText("organization list")).toBeInTheDocument();
    });

    it("sends an operator from diagnostics to the organization home", async () => {
        build("/orgs/org_1/diagnostico", "operator");

        expect(await screen.findByText("organization home")).toBeInTheDocument();
        expect(screen.queryByText("diagnostics")).toBeNull();
    });

    it("lets an administrator reach diagnostics", async () => {
        build("/orgs/org_1/diagnostico", "admin");

        expect(await screen.findByText("diagnostics")).toBeInTheDocument();
    });

    it("keeps a viewer away from the create route", async () => {
        build("/orgs/org_1/agents/new", "viewer");

        expect(await screen.findByText("organization home")).toBeInTheDocument();
        expect(screen.queryByText("new agent")).toBeNull();
    });

    it("lets an operator reach the create route", async () => {
        build("/orgs/org_1/agents/new", "operator");

        expect(await screen.findByText("new agent")).toBeInTheDocument();
    });

    it("hides the administrative rail items from non-administrators", () => {
        expect(allowedShellNav(SHELL_NAV_ADVANCED, false)).toHaveLength(0);
        expect(allowedShellNav(SHELL_NAV_ADVANCED, true)).toHaveLength(1);
    });
});
