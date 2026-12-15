import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setLocale, translate } from "../../i18n";
import { SessionProvider } from "../../session/Session";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { AccountSignup } from "./AccountSignup";

const ORGS = [{ id: "org_nova", name: "Teste Auth", slug: "teste-auth", status: "active" }];

function humanAuth() {
    return {
        access_token: "human_access",
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_novo",
            email: "ana@example.com",
            display_name: "Ana Souza",
            organizations: [{ org_id: "org_nova", name: "Teste Auth", roles: ["admin"] }],
        },
    };
}

function PanelOrg() {
    const { orgId = "" } = useParams();
    return <p>organization panel {orgId}</p>;
}

function SignupRoutes() {
    return (
        <Routes>
            <Route path="/signup" element={<AccountSignup />} />
            <Route path="/login" element={<p>login screen</p>} />
            <Route path="/orgs" element={<p>organization list</p>} />
            <Route path="/orgs/:orgId" element={<PanelOrg />} />
        </Routes>
    );
}

function build(entry = "/signup", withUiConfig = false) {
    return render(
        <MemoryRouter initialEntries={[entry]}>
            <ThemeProvider>
                {withUiConfig ? (
                    <UiConfigProvider>
                        <SessionProvider>
                            <SignupRoutes />
                        </SessionProvider>
                    </UiConfigProvider>
                ) : (
                    <SessionProvider>
                        <SignupRoutes />
                    </SessionProvider>
                )}
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function field(label: string | RegExp) {
    return screen.getByLabelText(label) as HTMLInputElement;
}

async function fill(password = "a long password", confirm = password) {
    await userEvent.type(field(translate("login.orgNameLabel")), "Teste Auth");
    await userEvent.type(field(translate("login.nameLabel")), "Ana Souza");
    await userEvent.type(field(/^E-mail/), "ana@example.com");
    await userEvent.type(field(/^Password/), password);
    await userEvent.type(field(translate("login.confirmLabel")), confirm);
    await userEvent.click(screen.getByRole("checkbox"));
}

function submitButton() {
    return screen.getByRole("button", { name: translate("login.signupSubmit") });
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en-US");
});

describe("AccountSignup", () => {
    it("opens on the plan and cycle chosen on the site and sends both to the identity service", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", {
                status: 200,
                body: { plans_url: "https://example.com/#planos" },
            })
            .respond("POST", "/v1/auth/signup", { status: 201, body: humanAuth() })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build("/signup?plano=expansao&ciclo=anual", true);

        expect(screen.getByText(translate("login.planExpansaoEyebrow"))).toBeInTheDocument();
        expect(screen.getByText(translate("login.planPriceExpansaoAnnual"))).toBeInTheDocument();
        expect(
            await screen.findByRole("link", { name: translate("login.changePlan") }),
        ).toHaveAttribute("href", "https://example.com/#planos");

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText("organization panel org_nova")).toBeInTheDocument();
        const signup = server.callsFor("POST", "/v1/auth/signup")[0];
        expect(signup?.body).toMatchObject({ plan_key: "growth", billing_cycle: "annual" });
    });

    it("falls back to the entry plan on unknown plan and cycle values", () => {
        build("/signup?plano=enterprise&ciclo=semestral");
        expect(screen.getByText(translate("login.planEyebrow"))).toBeInTheDocument();
        expect(screen.getByText(translate("login.planPrice"))).toBeInTheDocument();
    });

    it("creates the organization and the owner, then opens the Console already signed in", async () => {
        const server = new FakeServer()
            .respond("POST", "/v1/auth/signup", { status: 201, body: humanAuth() })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: ORGS, next_cursor: null },
            })
            .install();
        build();

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText("organization panel org_nova")).toBeInTheDocument();
        const signup = server.callsFor("POST", "/v1/auth/signup")[0];
        expect(signup?.body).toEqual({
            organization_name: "Teste Auth",
            display_name: "Ana Souza",
            email: "ana@example.com",
            password: "a long password",
            accept_terms: true,
            plan_key: "starter",
            billing_cycle: "monthly",
        });
        expect(signup?.credentials).toBe("include");
        expect(Object.keys(signup?.body as object)).toEqual([
            "organization_name",
            "display_name",
            "email",
            "password",
            "accept_terms",
            "plan_key",
            "billing_cycle",
        ]);

        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.kind).toBe("human");
        expect(recorded.role).toBe("admin");
        expect(recorded.token).toBeUndefined();
    });

    it("links the terms and the privacy policy in the consent and keeps the hint sentences apart", () => {
        const view = build();

        const consent = screen.getByRole("checkbox").closest("label");
        expect(Array.from(consent?.querySelectorAll("a") ?? []).map((link) => link.textContent)).toEqual([
            translate("login.legalTerms"),
            translate("login.legalPrivacy"),
        ]);
        expect(screen.getByText(translate("login.passwordHint"))).toBeInTheDocument();
        const wrapper = view.container.querySelector<HTMLElement>(".poph-auth__hint-more");
        expect(wrapper?.style.getPropertyValue("--poph-hint-more")).toContain(translate("login.passwordHintMore"));
    });

    it("refuses different passwords before calling the identity service", async () => {
        const server = new FakeServer().install();
        build();

        await fill("a long password", "another long password");
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.confirmMismatch"))).toBeInTheDocument();
        expect(screen.getByText(translate("login.signupFieldsTitle"))).toBeInTheDocument();
        await waitFor(() => expect(server.callsFor("POST", "/v1/auth/signup")).toHaveLength(0));
    });

    it("requires the terms and a valid e-mail", async () => {
        const server = new FakeServer().install();
        build();

        await userEvent.type(field(translate("login.orgNameLabel")), "Teste Auth");
        await userEvent.type(field(translate("login.nameLabel")), "Ana Souza");
        await userEvent.type(field(/^E-mail/), "ana@");
        await userEvent.type(field(/^Password/), "a long password");
        await userEvent.type(field(translate("login.confirmLabel")), "a long password");
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.emailInvalid"))).toBeInTheDocument();
        expect(screen.getByText(translate("login.termsRequired"))).toBeInTheDocument();
        await waitFor(() => expect(server.callsFor("POST", "/v1/auth/signup")).toHaveLength(0));
    });

    it("shows the e-mail in use on the field when the identity service answers 409", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/signup", {
                status: 409,
                body: { error: "email_taken", field: "email" },
            })
            .install();
        build();

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.emailInUse"))).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
    });

    it("shows the unavailable banner when the workspace could not be provisioned", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/signup", {
                status: 503,
                body: { error: "signup_unavailable" },
            })
            .install();
        build();

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.signupUnavailable"))).toBeInTheDocument();
    });

    it("shows the disabled banner when this address does not accept sign-ups", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/signup", {
                status: 404,
                body: { error: "signup_disabled" },
            })
            .install();
        build();

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.signupDisabled"))).toBeInTheDocument();
    });

    it("marks the field the identity service refused", async () => {
        new FakeServer()
            .respond("POST", "/v1/auth/signup", {
                status: 400,
                body: { error: "invalid_request", field: "organization_name" },
            })
            .install();
        build();

        await fill();
        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.orgRequired"))).toBeInTheDocument();
    });
});
