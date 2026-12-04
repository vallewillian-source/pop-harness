import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setLocale, translate } from "../i18n";
import { LAST_ORG_STORAGE_KEY, SessionProvider, useSession } from "../session/Session";
import { FakeServer } from "../testing/server";
import { UiConfigProvider } from "../ui/UiConfigProvider";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../ui/config";
import { Login } from "./Login";

const ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
];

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

function storedHuman(role: string) {
    return {
        scope: "org",
        orgs: ORGS,
        kind: "human",
        role,
        level: role === "admin" ? "admin" : role === "operator" ? "write" : "read",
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
            <SessionProvider>
                <Probe />
                <Routes>
                    <Route path="/login" element={<Login />} />
                    <Route path="/orgs" element={<p>organization list</p>} />
                    <Route path="/orgs/:orgId" element={<PanelOrg />} />
                </Routes>
            </SessionProvider>
        </MemoryRouter>,
    );
}

function PanelOrg() {
    const { orgId = "" } = useParams();
    return <p>organization panel {orgId}</p>;
}

function fieldEmail() {
    return screen.getByLabelText(/^E-mail/) as HTMLInputElement;
}

function fieldPassword() {
    return screen.getByLabelText(/^Password/) as HTMLInputElement;
}

function fieldToken() {
    return screen.getByLabelText(/^Access token/) as HTMLInputElement;
}

function serveOrgs(items: { id: string; name: string; slug: string; status: string }[]) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items, next_cursor: null },
        })
        .install();
}

async function signInWithPassword(email = "ana@example.com", password = "secret") {
    await userEvent.type(fieldEmail(), email);
    await userEvent.type(fieldPassword(), password);
    await userEvent.click(screen.getByRole("button", { name: "Sign in to Console" }));
}

async function signInWith(token: string) {
    await userEvent.click(screen.getByRole("button", { name: "Sign in with an access token" }));
    await userEvent.type(fieldToken(), token);
    await userEvent.click(screen.getByRole("button", { name: "Sign in to Console" }));
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en-US");
});

describe("Login", () => {
    it("shows the default product name and uses no card", () => {
        build();

        expect(screen.getByText("POP Harness")).toBeInTheDocument();
        expect(screen.getByText("P")).toHaveAttribute("aria-hidden", "true");
        expect(screen.getByRole("heading", { level: 1, name: "POP Harness Console" })).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).toBeNull();
    });

    it("renders the product name and logo from the UI configuration", () => {
        const config: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            product_name: "Acme Ops",
            logo_url: "https://cdn.example.com/acme.svg",
        };
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL) =>
                String(input).includes("/admin/v1/ui-config")
                    ? new Response(JSON.stringify(config), {
                          status: 200,
                          headers: { "Content-Type": "application/json" },
                      })
                    : new Response("", { status: 401 }),
            ),
        );

        render(
            <MemoryRouter initialEntries={["/login"]}>
                <UiConfigProvider initialConfig={config}>
                    <SessionProvider>
                        <Routes>
                            <Route path="/login" element={<Login />} />
                        </Routes>
                    </SessionProvider>
                </UiConfigProvider>
            </MemoryRouter>,
        );

        const image = screen.getByRole("img", { name: "Acme Ops" });
        expect(image).toHaveAttribute("src", "https://cdn.example.com/acme.svg");
    });

    it("offers e-mail and password, with the e-mail in focus and the password masked", () => {
        build();

        expect(fieldEmail()).toHaveFocus();
        expect(fieldEmail().type).toBe("email");
        expect(fieldPassword().type).toBe("password");
        expect(
            screen.getByText("Access with e-mail and password or with a token. Internal use."),
        ).toBeInTheDocument();
    });

    it("the show password button toggles the password visibility", async () => {
        build();

        await userEvent.click(screen.getByRole("button", { name: "Show password" }));

        expect(fieldPassword().type).toBe("text");
        expect(screen.getByRole("button", { name: "Hide password" })).toBeInTheDocument();
    });

    it("keeps the token sign-in as a secondary path", async () => {
        serveOrgs([]);
        build();

        await userEvent.click(screen.getByRole("button", { name: "Sign in with an access token" }));

        expect(fieldToken()).toHaveFocus();
        expect(fieldToken().type).toBe("password");
        expect(
            screen.getByText(/Administrative token generated with `poph token`/),
        ).toBeInTheDocument();
        expect(screen.getByText(/external identity token issued by the instance/)).toBeInTheDocument();

        await userEvent.click(screen.getByRole("button", { name: "Sign in with e-mail and password" }));
        expect(fieldEmail()).toBeInTheDocument();
    });

    it("signs in with e-mail and password, calls the issuer with credentials and keeps the access token only in memory", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/login", { status: 200, body: humanAuth("operator") })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        await signInWithPassword();

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        const login = server.callsFor("POST", "/v1/auth/login")[0];
        expect(login?.body).toEqual({ email: "ana@example.com", password: "secret" });
        expect(login?.credentials).toBe("include");

        const orgCall = server.callsFor("GET", "/admin/v1/orgs")[0];
        expect(orgCall?.headers["authorization"]).toBe("Bearer human_access");

        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.kind).toBe("human");
        expect(recorded.role).toBe("operator");
        expect(recorded.level).toBe("write");
        expect(recorded.token).toBeUndefined();
        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
    });

    it("a refused password shows the credentials error and does not navigate", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/login", {
                status: 401,
                body: { error: "invalid authentication" },
            })
            .install();
        build();

        await signInWithPassword("ana@example.com", "wrong");

        expect(await screen.findByText("Incorrect e-mail or password.")).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("validates e-mail and password on the screen before calling the issuer", async () => {
        const server = new FakeServer().install();
        build();

        await userEvent.click(screen.getByRole("button", { name: "Sign in to Console" }));
        expect(await screen.findByText("enter the e-mail")).toBeInTheDocument();

        await userEvent.type(fieldEmail(), "ana@example.com");
        await userEvent.click(screen.getByRole("button", { name: "Sign in to Console" }));
        expect(await screen.findByText("enter the password")).toBeInTheDocument();

        await waitFor(() =>
            expect(server.callsFor("POST", "/v1/auth/login")).toHaveLength(0),
        );
    });

    it("a connection failure shows the 'Offline' warning and stays on screen", async () => {
        vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
        build();

        await signInWithPassword();

        expect(await screen.findByText("Offline")).toBeInTheDocument();
        expect(screen.getByText(/Could not reach the instance/)).toBeInTheDocument();
        await waitFor(() => expect(fieldPassword()).toBeInTheDocument());
        expect(screen.queryByText("organization list")).toBeNull();
    });

    it("with no organization in the session, a valid token signs in and goes to /orgs, keeping the session in the tab", async () => {
        serveOrgs([]);
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("organization list")).toBeInTheDocument();
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.token).toBe("pophg_teste");
        expect(recorded.scope).toBe("global");
        expect(recorded.kind).toBe("token");
    });

    it("with organizations and none remembered, a valid token opens the first in the list", async () => {
        serveOrgs(ORGS);
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        expect(window.localStorage.getItem(LAST_ORG_STORAGE_KEY)).toBeNull();
    });

    it("a valid token opens the last organization remembered in localStorage", async () => {
        window.localStorage.setItem(LAST_ORG_STORAGE_KEY, "org_2");
        serveOrgs(ORGS);
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("organization panel org_2")).toBeInTheDocument();
        expect(window.localStorage.getItem(LAST_ORG_STORAGE_KEY)).toBe("org_2");
    });

    it("an external identity token without a prefix signs in and receives organization scope", async () => {
        serveOrgs([{ id: "org_1", name: "Old Market", slug: "old-market", status: "active" }]);
        build();

        await signInWith("eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ1c3JfMSJ9.c2lnbmF0dXJl");

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.token).toBe("eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ1c3JfMSJ9.c2lnbmF0dXJl");
        expect(recorded.scope).toBe("org");
    });

    it("a refused token shows the error on the field and does not navigate", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 401, body: { error: "unauthorized" } })
            .install();
        build();

        await signInWith("pophg_errado");

        expect(await screen.findByText(/Invalid or revoked token/)).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
        expect(fieldToken()).toBeInTheDocument();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("refreshes on boot and restores a human session without storing the access token", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify(storedHuman("operator")),
        );
        const server = new FakeServer()
            .respond("POST", "/v1/auth/refresh", { status: 200, body: humanAuth("operator") })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        expect(await screen.findByText("human:operator:write:limited:write")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(1);
        const orgCall = server.callsFor("GET", "/admin/v1/orgs")[0];
        expect(orgCall?.headers["authorization"]).toBe("Bearer human_access");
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
            .respond("POST", "/v1/auth/refresh", { status: 200, body: humanAuth("operator") })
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

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(3),
        );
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
                    return { status: 200, body: humanAuth("operator") };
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

        expect(await screen.findByText("Session ended")).toBeInTheDocument();
        expect(screen.getByTestId("probe")).toHaveTextContent("none");
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("switches the screen language and persists it in localStorage", async () => {
        build();

        await userEvent.click(
            screen.getByRole("button", { name: translate("common.languagePortuguese") }),
        );

        expect(document.documentElement.lang).toBe("pt-BR");
        expect(
            screen.getByRole("heading", { level: 1, name: translate("login.title") }),
        ).toBeInTheDocument();
        expect(screen.getByLabelText(/^Senha/)).toBeInTheDocument();
        expect(window.localStorage.getItem("poph-console.locale")).toBe("pt-BR");

        await userEvent.click(
            screen.getByRole("button", { name: translate("common.languageEnglish") }),
        );

        expect(
            screen.getByRole("heading", { level: 1, name: "POP Harness Console" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Access with e-mail and password or with a token. Internal use."),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Sign in to Console" })).toBeInTheDocument();
        expect(screen.getByLabelText(/^Password/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "English (United States)" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(document.documentElement.lang).toBe("en-US");
        expect(window.localStorage.getItem("poph-console.locale")).toBe("en-US");
    });
});
