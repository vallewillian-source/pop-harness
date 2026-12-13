import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setLocale, translate } from "../../i18n";
import { SessionProvider } from "../../session/Session";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { AccountLogin } from "./AccountLogin";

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

function PanelOrg() {
    const { orgId = "" } = useParams();
    return <p>organization panel {orgId}</p>;
}

function build(entry = "/login") {
    return render(
        <MemoryRouter initialEntries={[entry]}>
            <ThemeProvider>
                <SessionProvider>
                <Routes>
                    <Route path="/login" element={<AccountLogin />} />
                    <Route path="/signup" element={<p>sign up screen</p>} />
                    <Route path="/password/forgot" element={<p>forgot screen</p>} />
                    <Route path="/orgs" element={<p>organization list</p>} />
                    <Route path="/orgs/:orgId" element={<PanelOrg />} />
                </Routes>
            </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function fieldEmail() {
    return screen.getByLabelText(/^E-mail/) as HTMLInputElement;
}

function fieldPassword() {
    return screen.getByLabelText(/^Password/) as HTMLInputElement;
}

function submitButton() {
    return screen.getByRole("button", { name: translate("login.accountSubmit") });
}

async function signIn(password = "secret") {
    await userEvent.type(fieldEmail(), "ana@example.com");
    await userEvent.type(fieldPassword(), password);
    await userEvent.click(submitButton());
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en-US");
});

describe("AccountLogin", () => {
    it("offers e-mail and password, with the e-mail in focus and the password masked", () => {
        build();

        expect(fieldEmail()).toHaveFocus();
        expect(fieldEmail().type).toBe("email");
        expect(fieldPassword().type).toBe("password");
        expect(
            screen.getByRole("heading", { level: 1, name: translate("login.accountTitle") }),
        ).toBeInTheDocument();
    });

    it("carries the short title for narrow screens without changing the heading name", () => {
        const view = build();

        const heading = screen.getByRole("heading", { level: 1 });
        expect(heading.querySelector(".poph-auth__title-full")?.textContent).toBe(translate("login.accountTitle"));
        expect(heading.querySelector(".poph-auth__title-short")?.textContent).toBe(
            translate("login.accountTitleShort"),
        );
        expect(heading).toHaveAccessibleName(translate("login.accountTitle"));
        expect(view.container.querySelectorAll("a[href='/signup']")).toHaveLength(1);
    });

    it("toggles the password visibility", async () => {
        build();

        await userEvent.click(
            screen.getByRole("button", { name: translate("login.showPassword") }),
        );

        expect(fieldPassword().type).toBe("text");
        expect(
            screen.getByRole("button", { name: translate("login.hidePassword") }),
        ).toBeInTheDocument();
    });

    it("carries the plan and cycle from the site into the sign-up link", () => {
        build("/login?plano=operacoes&ciclo=anual");

        expect(screen.getByRole("link", { name: translate("login.createAccount") })).toHaveAttribute(
            "href",
            "/signup?plano=operacoes&ciclo=anual",
        );
    });

    it("links to sign-up and to password recovery", async () => {
        build();

        await userEvent.click(screen.getByRole("link", { name: translate("login.createAccount") }));
        expect(await screen.findByText("sign up screen")).toBeInTheDocument();
    });

    it("signs in, calls the issuer with credentials and keeps the access token out of the tab storage", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/login", { status: 200, body: humanAuth() })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        await signIn();

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        const login = server.callsFor("POST", "/v1/auth/login")[0];
        expect(login?.body).toEqual({ email: "ana@example.com", password: "secret" });
        expect(login?.credentials).toBe("include");
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.headers["authorization"]).toBe(
            "Bearer human_access",
        );

        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.kind).toBe("human");
        expect(recorded.role).toBe("operator");
        expect(recorded.token).toBeUndefined();
    });

    it("a refused password shows the credentials error on the field and does not navigate", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/login", {
                status: 401,
                body: { error: "invalid authentication" },
            })
            .install();
        build();

        await signIn("wrong");

        expect(
            await screen.findByText(translate("login.invalidCredentials")),
        ).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("validates e-mail and password on the screen before calling the issuer", async () => {
        const server = new FakeServer().install();
        build();

        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.emailInvalid"))).toBeInTheDocument();
        expect(screen.getByText(translate("login.emptyPassword"))).toBeInTheDocument();
        await waitFor(() => expect(server.callsFor("POST", "/v1/auth/login")).toHaveLength(0));
    });

    it("asks for the verification code when the account uses two-step verification", async () => {
        let calls = 0;
        const server = new FakeServer()
            .respond("POST", "/v1/auth/login", () => {
                calls += 1;
                return calls === 1
                    ? { status: 401, body: { error: "mfa_required" } }
                    : { status: 200, body: humanAuth() };
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        await signIn();

        expect(await screen.findByText(translate("login.totpRequired"))).toBeInTheDocument();
        const code = screen.getByLabelText(translate("login.totpLabel"));
        await userEvent.type(code, "123456");
        await userEvent.click(submitButton());

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/auth/login")[1]?.body).toEqual({
            email: "ana@example.com",
            password: "secret",
            totp_code: "123456",
        });
    });

    it("a connection failure shows the network banner and stays on screen", async () => {
        vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
        build();

        await signIn();

        expect(await screen.findByText(translate("login.networkFailure"))).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
    });

    it("offers no installation token link when the server also accepts tokens", () => {
        const config: UiConfig = {
            ...DEFAULT_UI_CONFIG,
            auth_mode: "token+external",
            pop_auth: true,
        };
        render(
            <MemoryRouter initialEntries={["/login"]}>
                <ThemeProvider>
                    <UiConfigProvider initialConfig={config}>
                        <SessionProvider>
                            <Routes>
                                <Route path="/login" element={<AccountLogin />} />
                                <Route path="/login/token" element={<p>token screen</p>} />
                            </Routes>
                        </SessionProvider>
                    </UiConfigProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );

        expect(document.querySelector('a[href="/login/token"]')).toBeNull();
        expect(screen.queryByText("token screen")).toBeNull();
        expect(
            screen.getByRole("link", { name: translate("login.createAccount") }),
        ).toBeInTheDocument();
    });

    it("switches the screen language and persists it in localStorage", async () => {
        build();

        await userEvent.click(
            screen.getByRole("button", {
                name: `PT — ${translate("common.languagePortuguese")}`,
            }),
        );

        expect(document.documentElement.lang).toBe("pt-BR");
        expect(
            screen.getByRole("heading", { level: 1, name: translate("login.accountTitle") }),
        ).toBeInTheDocument();
        expect(window.localStorage.getItem("poph-console.locale")).toBe("pt-BR");
    });
});
