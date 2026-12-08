import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setLocale, translate } from "../../i18n";
import { LAST_ORG_STORAGE_KEY, SessionProvider } from "../../session/Session";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { TokenLogin } from "./TokenLogin";

const ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
];

function PanelOrg() {
    const { orgId = "" } = useParams();
    return <p>organization panel {orgId}</p>;
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/login"]}>
            <ThemeProvider>
                <SessionProvider>
                <Routes>
                    <Route path="/login" element={<TokenLogin />} />
                    <Route path="/orgs" element={<p>organization list</p>} />
                    <Route path="/orgs/:orgId" element={<PanelOrg />} />
                </Routes>
            </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function buildWithConfig(config: UiConfig) {
    new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: config })
        .respond("POST", "/v1/auth/refresh", {
            status: 401,
            body: { error: "invalid authentication" },
        })
        .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
        .install();
    return render(
        <MemoryRouter initialEntries={["/login"]}>
            <ThemeProvider>
                <UiConfigProvider>
                    <SessionProvider>
                        <Routes>
                            <Route path="/login" element={<TokenLogin />} />
                        </Routes>
                    </SessionProvider>
                </UiConfigProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function fieldToken() {
    return screen.getByLabelText(translate("login.tokenInstallLabel")) as HTMLInputElement;
}

function submitButton() {
    return screen.getByRole("button", { name: translate("login.tokenSubmit") });
}

async function signInWith(token: string) {
    await userEvent.type(fieldToken(), token);
    await userEvent.click(submitButton());
}

function serveOrgs(items: { id: string; name: string; slug: string; status: string }[]) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items, next_cursor: null },
        })
        .install();
}

afterEach(() => {
    vi.unstubAllGlobals();
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en-US");
});

describe("TokenLogin", () => {
    it("shows only the installation token field, masked and in focus", () => {
        build();

        expect(
            screen.getByRole("heading", { level: 1, name: translate("login.tokenScreenTitle") }),
        ).toBeInTheDocument();
        expect(fieldToken()).toHaveFocus();
        expect(fieldToken().type).toBe("password");
        expect(screen.queryByLabelText(/^E-mail/)).toBeNull();
        expect(screen.queryByRole("link", { name: translate("login.createAccount") })).toBeNull();
    });

    it("toggles the token visibility", async () => {
        build();

        await userEvent.click(screen.getByRole("button", { name: translate("login.showToken") }));

        expect(fieldToken().type).toBe("text");
        expect(
            screen.getByRole("button", { name: translate("login.hideToken") }),
        ).toBeInTheDocument();
    });

    it("refuses an empty token before calling the instance", async () => {
        const server = new FakeServer().install();
        build();

        await userEvent.click(submitButton());

        expect(await screen.findByText(translate("login.emptyToken"))).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(0);
    });

    it("with no organization in the session, a valid token signs in and goes to /orgs", async () => {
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
    });

    it("an external identity token without a prefix signs in and receives organization scope", async () => {
        serveOrgs([{ id: "org_1", name: "Old Market", slug: "old-market", status: "active" }]);
        build();

        await signInWith("eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ1c3JfMSJ9.c2lnbmF0dXJl");

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.scope).toBe("org");
    });

    it("a refused token shows the error on the field and does not navigate", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 401, body: { error: "unauthorized" } })
            .install();
        build();

        await signInWith("pophg_errado");

        expect(await screen.findByText(translate("login.invalidToken"))).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
        expect(fieldToken()).toBeInTheDocument();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("a connection failure shows the unreachable banner and stays on screen", async () => {
        vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
        build();

        await signInWith("pophg_teste");

        expect(
            await screen.findByText(
                translate("login.unreachableInstance", { origin: window.location.origin }),
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
    });

    it("offers the installation token placeholder in a pure token installation", async () => {
        buildWithConfig({ ...DEFAULT_UI_CONFIG, auth_mode: "token" });

        await waitFor(() =>
            expect(fieldToken()).toHaveAttribute(
                "placeholder",
                translate("login.tokenPlaceholderInstall"),
            ),
        );
        expect(fieldToken().getAttribute("placeholder")).not.toContain("identidade");
    });

    it("offers the identity token placeholder when the server takes only the issuer token", async () => {
        buildWithConfig({ ...DEFAULT_UI_CONFIG, auth_mode: "external" });

        await waitFor(() =>
            expect(fieldToken()).toHaveAttribute(
                "placeholder",
                translate("login.tokenPlaceholderExternal"),
            ),
        );
    });

    it("offers both kinds of token when the server takes the two", async () => {
        buildWithConfig({ ...DEFAULT_UI_CONFIG, auth_mode: "token+external" });

        await waitFor(() =>
            expect(fieldToken()).toHaveAttribute(
                "placeholder",
                translate("login.tokenPlaceholder"),
            ),
        );
    });
});
