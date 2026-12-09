import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setToken } from "../../../api/client";
import { setLocale } from "../../../i18n";
import { directoryAccept as ptBRDirectoryAccept } from "../../../i18n/pt-BR/directoryAccept";
import { SessionProvider } from "../../../session/Session";
import { FakeServer } from "../../../testing/server";
import { ThemeProvider } from "../../../ui/theme";
import { AcceptInvitationScreen } from "./AcceptInvitationScreen";

const PREVIEW = {
    invitation: {
        organization: { id: "org_ext", name: "Aurora Clinic" },
        role: "admin",
        expires_at: "2030-01-01T12:00:00Z",
        email: "p***@example.com",
    },
};

const ORGS = [
    {
        id: "org_harness",
        name: "Aurora Clinic",
        slug: "clinica-aurora",
        status: "active",
        external_tenant_id: "org_ext",
    },
];

function humanAuth(accessToken = "human_access", email = "patricia@example.com") {
    return {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_patricia",
            email,
            display_name: "Patricia Lima",
            organizations: [{ org_id: "org_ext", name: "Aurora Clinic", roles: ["admin"] }],
        },
    };
}

function OrgHome() {
    const { orgId = "" } = useParams();
    return <p>organization home {orgId}</p>;
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/accept"]}>
            <ThemeProvider>
                <SessionProvider>
                    <Routes>
                        <Route path="/accept" element={<AcceptInvitationScreen />} />
                        <Route path="/login" element={<p>login screen</p>} />
                        <Route path="/orgs/:orgId/inicio" element={<OrgHome />} />
                        <Route path="/orgs" element={<p>organization list</p>} />
                    </Routes>
                </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function serveRefresh(server: FakeServer, auth: ReturnType<typeof humanAuth> | null) {
    if (auth === null) {
        server.respond("POST", "/v1/auth/refresh", {
            status: 401,
            body: { error: "invalid authentication" },
        });
    } else {
        server.respond("POST", "/v1/auth/refresh", { status: 200, body: auth });
    }
}

function serveOrgs(server: FakeServer) {
    server.respond("GET", "/admin/v1/orgs", {
        status: 200,
        body: { items: ORGS, next_cursor: null },
    });
}

function servePreview(server: FakeServer) {
    server.respond("POST", "/v1/directory/invitations/preview", {
        status: 200,
        body: PREVIEW,
    });
}

function address(fragment: string) {
    window.history.replaceState(null, "", `/accept${fragment}`);
}

function heading(name: string | RegExp) {
    return screen.getByRole("heading", { level: 1, name });
}

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    window.sessionStorage.clear();
    window.localStorage.clear();
    window.history.replaceState(null, "", "/");
    setLocale("en-US");
});

describe("AcceptInvitationScreen", () => {
    it("reads the token from the fragment, removes it from the address and previews the invitation", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server.install();
        build();

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "You were invited to Aurora Clinic",
            }),
        ).toBeInTheDocument();
        expect(window.location.hash).toBe("");
        expect(window.location.pathname).toBe("/accept");
        expect(window.location.search).toBe("");
        const preview = server.callsFor("POST", "/v1/directory/invitations/preview")[0];
        expect(preview?.body).toEqual({ token: "invite_secret" });
        expect(document.body.textContent).not.toContain("invite_secret");
    });

    it("shows the organization, the role, the masked e-mail and the expiration", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server.install();
        build();

        await screen.findByRole("heading", { level: 1 });
        expect(screen.getByText("Organization")).toBeInTheDocument();
        expect(screen.getByText("Role")).toBeInTheDocument();
        expect(screen.getByText("Invitation e-mail")).toBeInTheDocument();
        expect(screen.getByText("ADMIN")).toBeInTheDocument();
        expect(screen.getByText("p***@example.com")).toBeInTheDocument();
        expect(screen.getByText("Expires")).toBeInTheDocument();
        expect(screen.getByText(/2030/)).toBeInTheDocument();
    });

    it("creates the account and lands in the invited organization", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server
            .respond("POST", "/v1/directory/invitations/accept", {
                status: 200,
                body: humanAuth("accepted_access"),
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            });
        server.install();
        build();

        await screen.findByRole("heading", { level: 1 });
        await userEvent.type(screen.getByLabelText("Name"), "Patricia Lima");
        await userEvent.type(screen.getByLabelText("Password"), "a long password");
        await userEvent.type(screen.getByLabelText("Confirm password"), "a long password");
        await userEvent.click(
            screen.getByRole("button", { name: "Create account and enter" }),
        );

        expect(await screen.findByText("organization home org_harness")).toBeInTheDocument();
        const accept = server.callsFor("POST", "/v1/directory/invitations/accept")[0];
        expect(accept?.body).toEqual({
            token: "invite_secret",
            display_name: "Patricia Lima",
            password: "a long password",
        });
        expect(accept?.headers["authorization"]).toBeUndefined();
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.headers["authorization"]).toBe(
            "Bearer accepted_access",
        );

        const recorded = JSON.parse(
            window.sessionStorage.getItem("poph-console.sessao") ?? "{}",
        );
        expect(recorded.kind).toBe("human");
        expect(recorded.role).toBe("admin");
        expect(recorded.token).toBeUndefined();
        expect(JSON.stringify(recorded)).not.toContain("invite_secret");
    });

    it("accepts with the active human session and sends the bearer token", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, humanAuth("human_access"));
        serveOrgs(server);
        servePreview(server);
        server.respond("POST", "/v1/directory/invitations/accept", {
            status: 200,
            body: humanAuth("accepted_access"),
        });
        server.install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "You are already signed in" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Signed in as patricia@example.com")).toBeInTheDocument();
        await userEvent.click(
            screen.getByRole("button", { name: "Accept invitation and enter" }),
        );

        expect(await screen.findByText("organization home org_harness")).toBeInTheDocument();
        const accept = server.callsFor("POST", "/v1/directory/invitations/accept")[0];
        expect(accept?.body).toEqual({ token: "invite_secret" });
        expect(accept?.headers["authorization"]).toBe("Bearer human_access");
    });

    it("keeps the form usable when the acceptance is rate limited and retries safely", async () => {
        address("#invite_secret");
        let acceptCalls = 0;
        const server = new FakeServer();
        serveRefresh(server, humanAuth("human_access"));
        serveOrgs(server);
        servePreview(server);
        server.respond("POST", "/v1/directory/invitations/accept", () => {
            acceptCalls += 1;
            return acceptCalls === 1
                ? { status: 429, body: { code: "rate_limited", message: "slow down" } }
                : { status: 200, body: humanAuth("accepted_access") };
        });
        server.install();
        build();

        await screen.findByRole("heading", { level: 1, name: "You are already signed in" });
        await userEvent.click(
            screen.getByRole("button", { name: "Accept invitation and enter" }),
        );
        expect(
            await screen.findByText("Too many attempts in a row. Wait a minute and try again."),
        ).toBeInTheDocument();
        await userEvent.click(
            screen.getByRole("button", { name: "Accept invitation and enter" }),
        );

        expect(await screen.findByText("organization home org_harness")).toBeInTheDocument();
        expect(acceptCalls).toBe(2);
    });

    it("resumes the acceptance through the MFA flow when the session needs it", async () => {
        address("#invite_secret");
        let acceptCalls = 0;
        const server = new FakeServer();
        serveRefresh(server, humanAuth("human_access"));
        serveOrgs(server);
        servePreview(server);
        server
            .respond("POST", "/v1/directory/invitations/accept", () => {
                acceptCalls += 1;
                return acceptCalls === 1
                    ? { status: 401, body: { code: "mfa_required", message: "mfa required" } }
                    : { status: 200, body: humanAuth("after_mfa") };
            })
            .respond("POST", "/v1/auth/login", { status: 200, body: humanAuth("login_access") });
        server.install();
        build();

        await screen.findByRole("heading", { level: 1, name: "You are already signed in" });
        await userEvent.click(
            screen.getByRole("button", { name: "Accept invitation and enter" }),
        );

        expect(
            await screen.findByText(
                "Your account uses two-step verification. Enter the code to continue.",
            ),
        ).toBeInTheDocument();
        expect((screen.getByLabelText("E-mail") as HTMLInputElement).value).toBe(
            "patricia@example.com",
        );
        await userEvent.type(screen.getByLabelText("Password"), "a long password");
        await userEvent.click(screen.getByRole("button", { name: "Sign in and accept" }));

        expect(await screen.findByText("organization home org_harness")).toBeInTheDocument();
        expect(acceptCalls).toBe(2);
        expect(server.callsFor("POST", "/v1/directory/invitations/accept")[1]?.headers["authorization"]).toBe(
            "Bearer login_access",
        );
    });

    it("signs in with the verification code when the account uses MFA and then accepts", async () => {
        address("#invite_secret");
        let loginCalls = 0;
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server
            .respond("POST", "/v1/auth/login", () => {
                loginCalls += 1;
                return loginCalls === 1
                    ? { status: 401, body: { code: "mfa_required", message: "mfa required" } }
                    : { status: 200, body: humanAuth("login_access") };
            })
            .respond("POST", "/v1/directory/invitations/accept", {
                status: 200,
                body: humanAuth("accepted_access"),
            });
        serveOrgs(server);
        server.install();
        build();

        await screen.findByRole("heading", { level: 1 });
        await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
        await userEvent.type(screen.getByLabelText("E-mail"), "patricia@example.com");
        await userEvent.type(screen.getByLabelText("Password"), "a long password");
        await userEvent.click(screen.getByRole("button", { name: "Sign in and accept" }));

        expect(
            await screen.findByText(
                "Your account uses two-step verification. Enter the code to continue.",
            ),
        ).toBeInTheDocument();
        await userEvent.type(screen.getByLabelText("Verification code"), "123456");
        await userEvent.click(screen.getByRole("button", { name: "Sign in and accept" }));

        expect(await screen.findByText("organization home org_harness")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/auth/login")[1]?.body).toEqual({
            email: "patricia@example.com",
            password: "a long password",
            totp_code: "123456",
        });
        expect(server.callsFor("POST", "/v1/directory/invitations/accept")[0]?.headers["authorization"]).toBe(
            "Bearer login_access",
        );
    });

    it("shows the rate limit and retries the preview safely", async () => {
        address("#invite_secret");
        let previewCalls = 0;
        const server = new FakeServer();
        serveRefresh(server, null);
        server.respond("POST", "/v1/directory/invitations/preview", () => {
            previewCalls += 1;
            return previewCalls === 1
                ? { status: 429, body: { code: "rate_limited", message: "slow down" } }
                : { status: 200, body: PREVIEW };
        });
        server.install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Too many attempts" }),
        ).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Try again" }));

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "You were invited to Aurora Clinic",
            }),
        ).toBeInTheDocument();
        expect(previewCalls).toBe(2);
    });

    it("shows the disabled state with a way back to the login", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        server.respond("POST", "/v1/directory/invitations/preview", {
            status: 404,
            body: { code: "invitation_disabled", message: "disabled" },
        });
        server.install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Invitations are turned off" }),
        ).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Go to login" }));
        expect(await screen.findByText("login screen")).toBeInTheDocument();
    });

    it("treats an unusable invitation as its own state without leaking the token", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        server.respond("POST", "/v1/directory/invitations/preview", {
            status: 400,
            body: { code: "invitation_unavailable", message: "gone" },
        });
        server.install();
        build();

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "This invitation is no longer valid",
            }),
        ).toBeInTheDocument();
        expect(screen.getByText(/Ask whoever sent it for a new invitation/)).toBeInTheDocument();
        expect(document.body.textContent).not.toContain("invite_secret");
        await userEvent.click(screen.getByRole("button", { name: "Go to login" }));
        expect(await screen.findByText("login screen")).toBeInTheDocument();
    });

    it("shows a generic failure and lets the preview be retried", async () => {
        address("#invite_secret");
        let previewCalls = 0;
        const server = new FakeServer();
        serveRefresh(server, null);
        server.respond("POST", "/v1/directory/invitations/preview", () => {
            previewCalls += 1;
            return previewCalls === 1
                ? { status: 500, body: { code: "internal", message: "failed" } }
                : { status: 200, body: PREVIEW };
        });
        server.install();
        build();

        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "Could not load the invitation",
            }),
        ).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Try again" }));
        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: "You were invited to Aurora Clinic",
            }),
        ).toBeInTheDocument();
    });

    it("keeps the incomplete link state without calling the preview", async () => {
        address("");
        const server = new FakeServer();
        serveRefresh(server, null);
        server.install();
        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "This link is incomplete" }),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/directory/invitations/preview")).toHaveLength(0);
    });

    it("does not submit the invitation twice when the form is submitted twice", async () => {
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server.respond("POST", "/v1/directory/invitations/accept", {
            status: 400,
            body: { code: "invitation_unavailable", message: "gone" },
        });
        server.install();
        const view = build();

        await screen.findByRole("heading", { level: 1 });
        await userEvent.type(screen.getByLabelText("Name"), "Patricia Lima");
        await userEvent.type(screen.getByLabelText("Password"), "a long password");
        await userEvent.type(screen.getByLabelText("Confirm password"), "a long password");
        const form = view.container.querySelector("form");
        expect(form).not.toBeNull();
        if (form === null) return;
        fireEvent.submit(form);
        fireEvent.submit(form);

        await waitFor(() =>
            expect(server.callsFor("POST", "/v1/directory/invitations/accept")).toHaveLength(1),
        );
    });

    it("switches the copy to Brazilian Portuguese without touching the shared catalog", async () => {
        setLocale("pt-BR");
        address("#invite_secret");
        const server = new FakeServer();
        serveRefresh(server, null);
        servePreview(server);
        server.install();
        build();

        const title = ptBRDirectoryAccept.createTitle.replace("{organization}", "Aurora Clinic");
        expect(
            await screen.findByRole("heading", {
                level: 1,
                name: title,
            }),
        ).toBeInTheDocument();
        expect(heading(title)).toBeInTheDocument();
        expect(screen.getByText(ptBRDirectoryAccept.organizationLabel)).toBeInTheDocument();
    });
});
