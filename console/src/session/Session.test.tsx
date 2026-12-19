import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { avatarCacheSize, clearAvatarCache, requestAvatarSource } from "../api/avatars";
import { getToken } from "../api/client";
import { setLocale, translate } from "../i18n";
import { SessionProvider, useSession } from "./Session";
import { OrgSwitchError, consumeOrgNotice } from "./organization";
import { ThemeProvider } from "../ui/theme";
import { FakeServer } from "../testing/server";
import { stubLocation } from "../testing/location";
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

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";
const TENANT_MISSING = "tenant_missing";

function jwt(tenantId: string): string {
    const payload = window
        .btoa(JSON.stringify({ org_id: tenantId, sub: "usr_1", sid: "ses_1" }))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

const TOKEN_A = jwt(TENANT_A);
const TOKEN_B = jwt(TENANT_B);

const HARNESS_A = {
    id: "org_1",
    name: "Alpha",
    slug: "alpha",
    status: "active",
    external_tenant_id: TENANT_A,
};
const HARNESS_B = {
    id: "org_2",
    name: "Beta",
    slug: "beta",
    status: "active",
    external_tenant_id: TENANT_B,
};

const BOTH_MEMBERSHIPS = [
    { org_id: TENANT_A, name: "Alpha", roles: ["owner"] },
    { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
];

function tenantAuth(token: string, organizations: typeof BOTH_MEMBERSHIPS) {
    return {
        access_token: token,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations,
        },
    };
}

function orgsForToken(token: string) {
    return token === TOKEN_B ? [HARNESS_B] : [HARNESS_A];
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
    const {
        session,
        booting,
        role,
        level,
        canAdmin,
        canWrite,
        reloadOrgs,
        memberships,
        switching,
        switchOrganization,
        signOut,
        signInWithPassword,
        adoptHumanSession,
    } = useSession();
    const [switchError, setSwitchError] = useState("");
    const runSwitch = (tenantId: string) => {
        setSwitchError("");
        void switchOrganization(tenantId)
            .then(() => setSwitchError("resolved"))
            .catch((error: unknown) =>
                setSwitchError(error instanceof OrgSwitchError ? error.kind : "unexpected"),
            );
    };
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
            <output data-testid="memberships">
                {memberships
                    .map((membership) => `${membership.tenantId}:${membership.current ? "current" : "other"}`)
                    .join(",")}
            </output>
            <output data-testid="switching">{switching ? "switching" : "idle"}</output>
            <output data-testid="switch-error">{switchError}</output>
            <button type="button" onClick={() => void reloadOrgs().catch(() => {})}>
                reload orgs
            </button>
            <button type="button" onClick={() => runSwitch(TENANT_B)}>
                switch B
            </button>
            <button type="button" onClick={() => runSwitch(TENANT_MISSING)}>
                switch missing
            </button>
            <button type="button" onClick={() => signOut()}>
                sign out
            </button>
            <button
                type="button"
                onClick={() => void signInWithPassword("ana@example.com", "secret").catch(() => {})}
            >
                password login
            </button>
            <button
                type="button"
                onClick={() =>
                    void adoptHumanSession({
                        access_token: TOKEN_B,
                        token_type: "Bearer",
                        expires_in: 600,
                        user: {
                            id: "usr_1",
                            email: "ana@example.com",
                            display_name: "Ana",
                            organizations: [{ org_id: TENANT_B, name: "Beta", roles: ["viewer"] }],
                        },
                    }).catch(() => {})
                }
            >
                adopt session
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
    clearAvatarCache();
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

describe("active organization", () => {
    function pinTenant(tenantId: string) {
        window.sessionStorage.setItem("poph-console.activeTenant", tenantId);
    }

    function switchingAuth(token: string) {
        return {
            status: 200,
            body: { access_token: token, token_type: "Bearer", expires_in: 600 },
        };
    }

    it("re-asserts the tab organization on boot when a foreign tab switched the session", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        pinTenant(TENANT_A);
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_B, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_A))
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        expect(screen.getByTestId("memberships")).toHaveTextContent(
            "tenant_a:current,tenant_b:other",
        );
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(1);
        expect(switches[0]?.body).toEqual({ org_id: TENANT_A });
        expect(switches[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_B}`);
        expect(switches[0]?.credentials).toBe("include");
        expect(location.assign).not.toHaveBeenCalled();
        expect(getToken()).toBe(TOKEN_A);
    });

    it("re-asserts the tab organization on a 401 renew without swapping in place", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        pinTenant(TENANT_A);
        let refreshes = 0;
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                return {
                    status: 200,
                    body: tenantAuth(refreshes === 1 ? TOKEN_A : TOKEN_B, BOTH_MEMBERSHIPS),
                };
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_A))
            .respond("GET", "/admin/v1/orgs", () => {
                orgCalls += 1;
                if (orgCalls === 2) {
                    return { status: 401, body: { error: "unauthorized" } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));

        await waitFor(() => expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(3));
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(1);
        expect(server.callsFor("POST", "/v1/auth/switch-org")[0]?.body).toEqual({
            org_id: TENANT_A,
        });
        expect(location.assign).not.toHaveBeenCalled();
        expect(screen.getByTestId("probe")).toHaveTextContent("human:owner:admin:admin:write");
    });

    it("adopts the token organization with an access-ended notice when the membership was revoked", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        pinTenant(TENANT_A);
        const onlyB = [{ org_id: TENANT_B, name: "Beta", roles: ["viewer"] }];
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_B, onlyB),
            })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(screen.getByTestId("probe")).toHaveTextContent("booting");
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(0);
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBe("access-ended");
        expect(consumeOrgNotice()).toBe("access-ended");
        expect(consumeOrgNotice()).toBeNull();
    });

    it("adopts the token organization with a switch-failed notice when re-asserting fails", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        pinTenant(TENANT_A);
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_B, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", {
                status: 403,
                body: { code: "forbidden", message: "not a member" },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_B], next_cursor: null },
            })
            .install();
        build();

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(screen.getByTestId("probe")).toHaveTextContent("booting");
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBe("switch-failed");
    });

    it("takes the role of the active organization only", async () => {
        pinTenant(TENANT_B);
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_B, BOTH_MEMBERSHIPS),
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [HARNESS_B], next_cursor: null },
            })
            .install();
        build();

        expect(await screen.findByText("human:viewer:read:limited:read")).toBeInTheDocument();
        expect(screen.getByTestId("memberships")).toHaveTextContent(
            "tenant_a:other,tenant_b:current",
        );
    });

    it("switches organization, verifies the harness tenant and navigates fully", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_B))
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B);
        expect(getToken()).toBe(TOKEN_A);
        expect(screen.getByTestId("switching")).toHaveTextContent("switching");
        expect(screen.getByTestId("switch-error")).toHaveTextContent("");
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(1);
        expect(switches[0]?.body).toEqual({ org_id: TENANT_B });
        expect(switches[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(switches[0]?.credentials).toBe("include");
        const lookups = server
            .callsFor("GET", "/admin/v1/orgs")
            .filter((call) => call.headers["authorization"] === `Bearer ${TOKEN_B}`);
        expect(lookups).toHaveLength(1);
    });

    it("clears cached avatar object URLs on organization switch and sign-out", async () => {
        const createObjectURL = vi.fn();
        const revokeObjectURL = vi.fn();
        let sequence = 0;
        createObjectURL.mockImplementation(() => `blob:avatar-${++sequence}`);
        Object.defineProperty(URL, "createObjectURL", {
            configurable: true,
            writable: true,
            value: createObjectURL,
        });
        Object.defineProperty(URL, "revokeObjectURL", {
            configurable: true,
            writable: true,
            value: revokeObjectURL,
        });
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        new FakeServer()
            .respond("GET", "/avatar", {
                status: 200,
                text: "image-bytes",
                headers: { "cache-control": "private, max-age=60", etag: '"v1"' },
            })
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_B))
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await requestAvatarSource({
            orgId: "org_1",
            conversationId: "conv_1",
            kind: "contact",
            version: "v1",
        });
        expect(avatarCacheSize()).toBe(1);

        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() => expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"));
        expect(avatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");

        await requestAvatarSource({
            orgId: "org_2",
            conversationId: "conv_2",
            kind: "contact",
            version: "v2",
        });
        expect(avatarCacheSize()).toBe(1);

        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(avatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-2");
    });

    it("keeps the current organization when the switch is refused and allows a retry", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", (call) => {
                const orgId = (call.body as { org_id?: unknown } | undefined)?.org_id;
                if (orgId === TENANT_B) return switchingAuth(TOKEN_B);
                return { status: 403, body: { code: "forbidden", message: "not a member" } };
            })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "switch missing" }));

        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("not-a-member"),
        );
        expect(screen.getByTestId("switching")).toHaveTextContent("idle");
        expect(screen.getByTestId("probe")).toHaveTextContent("human:owner:admin:admin:write");
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        expect(location.assign).not.toHaveBeenCalled();

        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
    });

    it("switches back when the harness lookup fails after a successful switch", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", (call) => {
                const orgId = (call.body as { org_id?: unknown } | undefined)?.org_id;
                return switchingAuth(orgId === TENANT_B ? TOKEN_B : TOKEN_A);
            })
            .respond("GET", "/admin/v1/orgs", (call) => {
                if (call.headers["authorization"] === `Bearer ${TOKEN_B}`) {
                    return { status: 500, body: { code: "internal", message: "boom" } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));

        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("lookup-failed"),
        );
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(2);
        expect(switches[1]?.body).toEqual({ org_id: TENANT_A });
        expect(switches[1]?.headers["authorization"]).toBe(`Bearer ${TOKEN_B}`);
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        expect(screen.getByTestId("switching")).toHaveTextContent("idle");
        expect(screen.getByTestId("probe")).toHaveTextContent("human:owner:admin:admin:write");
        expect(getToken()).toBe(TOKEN_A);
        expect(location.assign).not.toHaveBeenCalled();
    });

    it("switches back when the switched organization is not mapped in the harness", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", (call) => {
                const orgId = (call.body as { org_id?: unknown } | undefined)?.org_id;
                return switchingAuth(orgId === TENANT_B ? TOKEN_B : TOKEN_A);
            })
            .respond("GET", "/admin/v1/orgs", (call) => {
                if (call.headers["authorization"] === `Bearer ${TOKEN_B}`) {
                    return { status: 200, body: { items: [], next_cursor: null } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));

        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("org-not-mapped"),
        );
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(2);
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        expect(location.assign).not.toHaveBeenCalled();
    });

    it("leaves token sessions unchanged: no memberships and no switch calls", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify({
                token: "poph_token",
                scope: "org",
                orgs: ORGS,
                kind: "token",
                role: null,
                level: "admin",
                user: null,
            }),
        );
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_B))
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        expect(screen.getByTestId("memberships")).toHaveTextContent("");
        expect(screen.getByTestId("switching")).toHaveTextContent("idle");
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("no-human-session"),
        );
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(0);
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(0);
        expect(screen.getByTestId("probe")).toHaveTextContent("token:none:admin:admin:write");
    });

    it("resets the tab organization on password login, adoption and sign-out", async () => {
        pinTenant("tenant_stale");
        window.sessionStorage.setItem("poph-console.orgNotice", "access-ended");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 401,
                body: { error: "invalid authentication" },
            })
            .respond("POST", "/v1/auth/login", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("none")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "password login" }));
        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBeNull();

        await userEvent.click(screen.getByRole("button", { name: "adopt session" }));
        await waitFor(() =>
            expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B),
        );
        expect(screen.getByTestId("probe")).toHaveTextContent("human:viewer:read:limited:read");

        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBeNull();
        expect(server.callsFor("POST", "/v1/auth/logout")).toHaveLength(1);
    });

    it("does not leave a stale pin or notice when adopting a session fails to load orgs", async () => {
        pinTenant(TENANT_A);
        window.sessionStorage.setItem("poph-console.orgNotice", "access-ended");
        new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 401,
                body: { error: "invalid authentication" },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 500,
                body: { code: "internal", message: "boom" },
            })
            .install();
        build();

        expect(await screen.findByText("none")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "adopt session" }));
        await waitFor(() =>
            expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBeNull(),
        );
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBeNull();
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
    });

    it("adopts on a 401 renew without retrying the original request with the foreign token", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        pinTenant(TENANT_A);
        const onlyB = [{ org_id: TENANT_B, name: "Beta", roles: ["viewer"] }];
        let refreshes = 0;
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                return {
                    status: 200,
                    body: tenantAuth(refreshes === 1 ? TOKEN_A : TOKEN_B, refreshes === 1 ? BOTH_MEMBERSHIPS : onlyB),
                };
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_A))
            .respond("GET", "/admin/v1/orgs", (call) => {
                orgCalls += 1;
                if ((call.headers["authorization"] ?? "").includes(TOKEN_B)) {
                    return { status: 200, body: { items: [HARNESS_B], next_cursor: null } };
                }
                if (orgCalls === 2) {
                    return { status: 401, body: { error: "unauthorized" } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        const orgsCalls = server.callsFor("GET", "/admin/v1/orgs");
        expect(orgsCalls).toHaveLength(3);
        expect(orgsCalls[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(orgsCalls[1]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(orgsCalls[2]?.headers["authorization"]).toBe(`Bearer ${TOKEN_B}`);
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(0);
        expect(getToken()).toBe(TOKEN_A);
        expect(screen.getByTestId("probe")).toHaveTextContent("human:owner:admin:admin:write");
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBe("access-ended");
    });

    it("navigates instead of swapping in place after a rollback with no previous tenant", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        let refreshes = 0;
        let legacyCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                return {
                    status: 200,
                    body: tenantAuth(refreshes === 1 ? "human_access" : TOKEN_B, BOTH_MEMBERSHIPS),
                };
            })
            .respond("POST", "/v1/auth/switch-org", {
                status: 200,
                body: { access_token: "switched_opaque", token_type: "Bearer", expires_in: 600 },
            })
            .respond("GET", "/admin/v1/orgs", (call) => {
                const authorization = call.headers["authorization"] ?? "";
                if (authorization.includes("switched_opaque")) {
                    return { status: 200, body: { items: [], next_cursor: null } };
                }
                if (authorization.includes(TOKEN_B)) {
                    return { status: 200, body: { items: [HARNESS_B], next_cursor: null } };
                }
                legacyCalls += 1;
                if (legacyCalls === 1) {
                    return { status: 200, body: { items: ORGS, next_cursor: null } };
                }
                return { status: 401, body: { error: "unauthorized" } };
            })
            .install();
        build();

        expect(await screen.findByText("human:none:read:limited:read")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("org-not-mapped"),
        );
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBeNull();
        expect(location.assign).not.toHaveBeenCalled();

        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));
        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_B);
        expect(window.sessionStorage.getItem("poph-console.orgNotice")).toBe("switch-failed");
        expect(getToken()).toBe("human_access");
        expect(screen.getByTestId("probe")).toHaveTextContent("human:none:read:limited:read");
        const tokenBCalls = server
            .callsFor("GET", "/admin/v1/orgs")
            .filter((call) => (call.headers["authorization"] ?? "").includes(TOKEN_B));
        expect(tokenBCalls).toHaveLength(1);
    });

    function gateFetch(predicate: (url: string) => boolean) {
        const realFetch = globalThis.fetch;
        let releaseGate: () => void = () => undefined;
        const gate = new Promise<void>((resolve) => {
            releaseGate = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if (predicate(url)) await gate;
                return realFetch(input, init);
            }),
        );
        return { release: () => releaseGate() };
    }

    it("waits for a pending refresh before switching organizations", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        let refreshes = 0;
        let orgCalls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                return { status: 200, body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS) };
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_B))
            .respond("GET", "/admin/v1/orgs", (call) => {
                orgCalls += 1;
                if ((call.headers["authorization"] ?? "").includes(TOKEN_B)) {
                    return { status: 200, body: { items: [HARNESS_B], next_cursor: null } };
                }
                if (orgCalls === 2) {
                    return { status: 401, body: { error: "unauthorized" } };
                }
                return { status: 200, body: { items: [HARNESS_A], next_cursor: null } };
            })
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        let armed = false;
        const gate = gateFetch((url) => armed && url.includes("/v1/auth/refresh"));
        armed = true;
        await userEvent.click(screen.getByRole("button", { name: "reload orgs" }));
        await waitFor(() => expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(2));
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await new Promise((resolve) => setTimeout(resolve, 20));
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(0);
        gate.release();

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(2);
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(1);
        expect(switches[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(switches[0]?.body).toEqual({ org_id: TENANT_B });
    });

    it("rejects a second switch while one is already in progress", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: tenantAuth(TOKEN_A, BOTH_MEMBERSHIPS),
            })
            .respond("POST", "/v1/auth/switch-org", () => switchingAuth(TOKEN_B))
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken((call.headers["authorization"] ?? "").replace("Bearer ", "")),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("human:owner:admin:admin:write")).toBeInTheDocument();
        const gate = gateFetch((url) => url.includes("/v1/auth/switch-org"));
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() => expect(screen.getByTestId("switching")).toHaveTextContent("switching"));
        await userEvent.click(screen.getByRole("button", { name: "switch B" }));
        await waitFor(() =>
            expect(screen.getByTestId("switch-error")).toHaveTextContent("already-switching"),
        );
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(0);
        gate.release();

        await waitFor(() =>
            expect(location.assign).toHaveBeenCalledWith("/orgs/org_2/inicio"),
        );
        expect(server.callsFor("POST", "/v1/auth/switch-org")).toHaveLength(1);
    });
});

describe("sign-out notification cleanup", () => {
    function storeServiceWorker(
        subscription: { endpoint: string; unsubscribe: ReturnType<typeof vi.fn> } | null,
    ) {
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => subscription),
            },
        };
        const container = {
            getRegistration: vi.fn(async () => registration),
        };
        vi.stubGlobal("navigator", { ...globalThis.navigator, serviceWorker: container });
        return { container, registration, subscription };
    }

    function storedTokenSession(token = "poph_org_token") {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify({
                token,
                scope: "org",
                orgs: ORGS,
                kind: "token",
                role: null,
                level: "admin",
                user: null,
            }),
        );
    }

    it("removes the current organization subscription by endpoint before clearing the token", async () => {
        storedTokenSession();
        window.sessionStorage.setItem("poph-console.activeTenant", "org_2");
        const unsubscribe = vi.fn(async () => true);
        const { container } = storeServiceWorker({
            endpoint: "https://push.example.test/subscription/sign-out",
            unsubscribe,
        });
        const order: string[] = [];
        let releaseRemove: () => void = () => undefined;
        const removeGate = new Promise<void>((resolve) => {
            releaseRemove = resolve;
        });
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .install();
        const innerFetch = globalThis.fetch;
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if (url.includes("/push/subscriptions/remove")) {
                    order.push(`remove-start:${getToken()}`);
                    await removeGate;
                    order.push(`remove-done:${getToken()}`);
                }
                return innerFetch(input, init);
            }),
        );
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        await waitFor(() => expect(order).toContain("remove-start:poph_org_token"));
        expect(getToken()).toBe("poph_org_token");
        releaseRemove();
        await waitFor(() => expect(getToken()).toBeNull());
        expect(order).toEqual([
            "remove-start:poph_org_token",
            "remove-done:poph_org_token",
        ]);
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.url).toBe("/admin/v1/orgs/org_2/push/subscriptions/remove");
        expect(call?.body).toEqual({
            endpoint: "https://push.example.test/subscription/sign-out",
        });
        expect(call?.url).not.toContain("subscription/sign-out");
        expect(call?.headers["authorization"]).toBe("Bearer poph_org_token");
        expect(container.getRegistration).toHaveBeenCalledOnce();
        expect(unsubscribe).not.toHaveBeenCalled();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("clears the token without a server call when the current organization has no subscription", async () => {
        storedTokenSession();
        window.sessionStorage.setItem("poph-console.activeTenant", "org_1");
        storeServiceWorker(null);
        const server = new FakeServer().install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        await waitFor(() => expect(getToken()).toBeNull());
        expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(0);
    });


    it("prefers the tab active organization over a conflicting shared last organization", async () => {
        storedTokenSession();
        window.sessionStorage.setItem("poph-console.activeTenant", "org_1");
        window.localStorage.setItem("poph-console.lastOrgId", "org_2");
        storeServiceWorker({
            endpoint: "https://push.example.test/subscription/tab-org",
            unsubscribe: vi.fn(async () => true),
        });
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        await waitFor(() =>
            expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(1),
        );
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.url).toBe("/admin/v1/orgs/org_1/push/subscriptions/remove");
        await waitFor(() => expect(getToken()).toBeNull());
    });

    it("prefers the current route organization over the tab active organization", async () => {
        stubLocation("https://console.example.com/orgs/org_2/inicio");
        storedTokenSession();
        window.sessionStorage.setItem("poph-console.activeTenant", "org_1");
        window.localStorage.setItem("poph-console.lastOrgId", "org_1");
        storeServiceWorker({
            endpoint: "https://push.example.test/subscription/route-org",
            unsubscribe: vi.fn(async () => true),
        });
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        await waitFor(() =>
            expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(1),
        );
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.url).toBe("/admin/v1/orgs/org_2/push/subscriptions/remove");
        await waitFor(() => expect(getToken()).toBeNull());
    });

    it("keeps the outgoing token bound to the removal and leaves a new login intact", async () => {
        storedTokenSession();
        window.sessionStorage.setItem("poph-console.activeTenant", "org_1");
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => ({
                    endpoint: "https://push.example.test/subscription/old",
                    unsubscribe: vi.fn(async () => true),
                })),
            },
        };
        let releaseRead: () => void = () => undefined;
        const readGate = new Promise<typeof registration>((resolve) => {
            releaseRead = () => resolve(registration);
        });
        vi.stubGlobal("navigator", {
            ...globalThis.navigator,
            serviceWorker: { getRegistration: vi.fn(async () => await readGate) },
        });
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken(
                        (call.headers["authorization"] ?? "").replace("Bearer ", ""),
                    ),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        await userEvent.click(screen.getByRole("button", { name: "adopt session" }));
        expect(await screen.findByText("human:viewer:read:limited:read")).toBeInTheDocument();
        expect(getToken()).toBe(TOKEN_B);
        releaseRead();
        await waitFor(() =>
            expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(1),
        );
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.headers["authorization"]).toBe("Bearer poph_org_token");
        expect(call?.url).toBe("/admin/v1/orgs/org_1/push/subscriptions/remove");
        expect(getToken()).toBe(TOKEN_B);
    });

    it("does not clear a new login that reuses the identical token", async () => {
        storedTokenSession(TOKEN_B);
        window.sessionStorage.setItem("poph-console.activeTenant", "org_1");
        const registration = {
            pushManager: {
                getSubscription: vi.fn(async () => ({
                    endpoint: "https://push.example.test/subscription/same",
                    unsubscribe: vi.fn(async () => true),
                })),
            },
        };
        let releaseRead: () => void = () => undefined;
        const readGate = new Promise<typeof registration>((resolve) => {
            releaseRead = () => resolve(registration);
        });
        vi.stubGlobal("navigator", {
            ...globalThis.navigator,
            serviceWorker: { getRegistration: vi.fn(async () => await readGate) },
        });
        const server = new FakeServer()
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .respond("GET", "/admin/v1/orgs", (call) => ({
                status: 200,
                body: {
                    items: orgsForToken(
                        (call.headers["authorization"] ?? "").replace("Bearer ", ""),
                    ),
                    next_cursor: null,
                },
            }))
            .install();
        build();

        expect(await screen.findByText("token:none:admin:admin:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        await userEvent.click(screen.getByRole("button", { name: "adopt session" }));
        expect(await screen.findByText("human:viewer:read:limited:read")).toBeInTheDocument();
        expect(getToken()).toBe(TOKEN_B);
        releaseRead();
        await waitFor(() =>
            expect(server.callsFor("POST", "/push/subscriptions/remove")).toHaveLength(1),
        );
        const [call] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(call?.headers["authorization"]).toBe(`Bearer ${TOKEN_B}`);
        expect(getToken()).toBe(TOKEN_B);
    });

    it("removes the push subscription before logging out the human session", async () => {
        const location = stubLocation("https://console.example.com/orgs/org_1/inicio");
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify(storedHuman("operator")),
        );
        storeServiceWorker({
            endpoint: "https://push.example.test/subscription/human",
            unsubscribe: vi.fn(async () => true),
        });
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", {
                status: 200,
                body: { ...humanAuth("operator"), access_token: TOKEN_A },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .respond("POST", "/push/subscriptions/remove", { status: 204 })
            .respond("POST", "/v1/auth/logout", { status: 204 })
            .install();
        const innerFetch = globalThis.fetch;
        const order: string[] = [];
        let releaseRemove: () => void = () => undefined;
        const removeGate = new Promise<void>((resolve) => {
            releaseRemove = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if (url.includes("/push/subscriptions/remove")) {
                    order.push("remove");
                    await removeGate;
                }
                if (url.endsWith("/v1/auth/logout")) order.push("logout");
                return innerFetch(input, init);
            }),
        );
        build();

        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        await waitFor(() => expect(order).toContain("remove"));
        expect(order).toEqual(["remove"]);
        expect(server.callsFor("POST", "/v1/auth/logout")).toHaveLength(0);
        expect(getToken()).toBe(TOKEN_A);
        releaseRemove();
        await waitFor(() => expect(order).toContain("logout"));
        expect(order).toEqual(["remove", "logout"]);
        const [removeCall] = server.callsFor("POST", "/push/subscriptions/remove");
        expect(removeCall?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(removeCall?.url).toBe("/admin/v1/orgs/org_1/push/subscriptions/remove");
        await waitFor(() => expect(getToken()).toBeNull());
        expect(location.assign).not.toHaveBeenCalled();
    });

});
