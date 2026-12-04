
import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useParams } from "react-router-dom";
import { setLocale, translate } from "../i18n";
import { LAST_ORG_STORAGE_KEY, SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { Login } from "./Login";

const ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
];

function build() {
    return render(
        <MemoryRouter initialEntries={["/login"]}>
            <SessionProvider>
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

function fieldToken() {
    return screen.getByLabelText(/Access token/) as HTMLInputElement;
}

function serveOrgs(items: { id: string; name: string; slug: string; status: string }[]) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs", {
            status: 200,
            body: { items, next_cursor: null },
        })
        .install();
}

async function signInWith(token: string) {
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
    it("shows the POP HARNESS brand and uses no card", () => {
        build();

        expect(screen.getByText("POP HARNESS")).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 1, name: "POP Harness Console" })).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).toBeNull();
    });

    it("the token field has a visible label and is the initial focus", () => {
        build();

        expect(fieldToken()).toHaveFocus();
        expect(fieldToken().type).toBe("password");
    });

    it("shows the internal use notice and covers the administrative token and the external identity token", () => {
        build();

        expect(
            screen.getByText(
                "Access with an administrative token or an external identity token. Internal use.",
            ),
        ).toBeInTheDocument();
        expect(screen.getByText(/Administrative token generated with `poph token`/)).toBeInTheDocument();
        expect(screen.getByText(/external identity token issued by the instance/)).toBeInTheDocument();
        expect(screen.getByText(/An external identity token follows the organizations/)).toBeInTheDocument();
    });

    it("the show token button toggles the field visibility", async () => {
        build();

        await userEvent.click(screen.getByRole("button", { name: "Show token" }));

        expect(fieldToken().type).toBe("text");
        expect(screen.getByRole("button", { name: "Hide token" })).toBeInTheDocument();
    });

    it("with no organization in the session, a valid token signs in and goes to /orgs, keeping the session in the tab", async () => {
        serveOrgs([]);
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("organization list")).toBeInTheDocument();
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.token).toBe("pophg_teste");
        expect(recorded.scope).toBe("global");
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

    it("a remembered record no longer in the session falls back to the first organization", async () => {
        window.localStorage.setItem(LAST_ORG_STORAGE_KEY, "org_that_left");
        serveOrgs(ORGS);
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("organization panel org_1")).toBeInTheDocument();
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
        const server = new FakeServer();
        server
            .respond("GET", "/admin/v1/orgs", { status: 401, body: { error: "unauthorized" } })
            .install();
        build();

        await signInWith("pophg_errado");

        expect(
            await screen.findByText(/Invalid or revoked token/),
        ).toBeInTheDocument();
        expect(screen.queryByText("organization list")).toBeNull();
        expect(fieldToken()).toBeInTheDocument();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
    });

    it("a connection failure shows the 'Offline' warning and stays on screen", async () => {
        vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
        build();

        await signInWith("pophg_teste");

        expect(await screen.findByText("Offline")).toBeInTheDocument();
        expect(screen.getByText(/Could not reach the instance/)).toBeInTheDocument();
        await waitFor(() => expect(fieldToken()).toBeInTheDocument());
        expect(screen.queryByText("organization list")).toBeNull();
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
        expect(window.localStorage.getItem("poph-console.locale")).toBe("pt-BR");

        await userEvent.click(
            screen.getByRole("button", { name: translate("common.languageEnglish") }),
        );

        expect(
            screen.getByRole("heading", { level: 1, name: "POP Harness Console" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Access with an administrative token or an external identity token. Internal use."),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Sign in to Console" })).toBeInTheDocument();
        expect(screen.getByLabelText(/Access token/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "English (United States)" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(document.documentElement.lang).toBe("en-US");
        expect(window.localStorage.getItem("poph-console.locale")).toBe("en-US");
    });
});
