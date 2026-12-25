import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { ConsoleModeProvider } from "../components/shell/mode";
import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { CompaniesScreen } from "./companies/CompaniesScreen";

function prepareSession(scope: "global" | "org") {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({
            token: scope === "global" ? "pophg_test" : "poph_org_test",
            scope,
            orgs: [],
            kind: "token",
            role: null,
            level: "admin",
            user: null,
        }),
    );
}

function modelJson(configured: boolean, reloadState = "idle", generation = 0) {
    const url = configured ? "https://openrouter.ai/api/v1" : "";
    const name = configured ? "deepseek/deepseek-v4.1-flash" : "";
    return {
        effective: {
            url_base: url,
            model: name,
            has_key: configured,
            url_base_source: configured ? "saved" : "default",
            model_source: configured ? "saved" : "default",
            key_source: configured ? "saved" : "default",
            url_base_read_only: false,
            model_read_only: false,
            key_read_only: false,
        },
        saved: { url_base: url, model: name, has_key: configured },
        reload: { state: reloadState, generation, reason: null },
    };
}

function build() {
    return render(
        <SessionProvider>
            <MemoryRouter initialEntries={["/orgs"]}>
                <ConsoleModeProvider>
                    <GuardChangesProvider>
                        <Routes>
                            <Route path="/orgs" element={<CompaniesScreen />} />
                            <Route path="/orgs/:orgId" element={<div>Organization home</div>} />
                            <Route path="/orgs/:orgId/inicio" element={<div>Organization home</div>} />
                        </Routes>
                    </GuardChangesProvider>
                </ConsoleModeProvider>
            </MemoryRouter>
        </SessionProvider>,
    );
}

beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Companies first-run setup", () => {
    it("shows Connect a model on an empty server, then the choices, and Start from scratch opens the current form", async () => {
        const user = userEvent.setup();
        prepareSession("global");
        let applied = false;
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", "/admin/v1/instance/model", () => ({
                status: 200,
                body: applied ? modelJson(true, "applied", 2) : modelJson(false),
            }))
            .respond("PUT", "/admin/v1/instance/model", () => {
                applied = true;
                return { status: 200, body: modelJson(false, "applying", 2) };
            })
            .install();
        build();

        expect(await screen.findByRole("heading", { name: "Set up your server" })).toBeInTheDocument();
        expect(await screen.findByRole("heading", { name: "Connect a model" })).toBeInTheDocument();
        expect(screen.queryByText("No companies yet")).toBeNull();

        await user.type(document.getElementById("poph-setup-address")!, "https://openrouter.ai/api/v1");
        await user.type(document.getElementById("poph-setup-model")!, "deepseek/deepseek-v4.1-flash");
        await user.type(document.getElementById("poph-setup-key")!, "sk-secret");
        await user.click(screen.getByRole("button", { name: "Save" }));

        expect(
            await screen.findByRole("heading", { name: "How do you want to start?" }),
        ).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Start from scratch" }));
        expect(await screen.findByRole("dialog", { name: "New company" })).toBeInTheDocument();
    });

    it("shows the two choices directly when the model is already configured", async () => {
        prepareSession("global");
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", "/admin/v1/instance/model", { status: 200, body: modelJson(true, "applied", 1) })
            .install();
        build();

        expect(
            await screen.findByRole("heading", { name: "How do you want to start?" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
        expect(screen.getByRole("button", { name: "Try the example company" })).toBeInTheDocument();
    });

    it("an org-scope identity never calls the instance model and keeps the current empty state", async () => {
        prepareSession("org");
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
            .install();
        build();

        expect(await screen.findByText("No companies yet")).toBeInTheDocument();
        expect(server.callsFor("GET", "/instance/model")).toHaveLength(0);
        expect(server.callsFor("PUT", "/instance/model")).toHaveLength(0);
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
        expect(screen.queryByRole("heading", { name: "How do you want to start?" })).toBeNull();
    });

    it("falls back to the current empty state in managed_mode_required", async () => {
        prepareSession("global");
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", "/admin/v1/instance/model", {
                status: 409,
                body: { code: "managed_mode_required", message: "not managed", details: null },
            })
            .install();
        build();

        expect(await screen.findByText("No companies yet")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Create first company" })).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
    });

    it("falls back to the current empty state when the instance model answers 403", async () => {
        prepareSession("global");
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", "/admin/v1/instance/model", {
                status: 403,
                body: { code: "forbidden", message: "no platform identity", details: null },
            })
            .install();
        build();

        expect(await screen.findByText("No companies yet")).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Connect a model" })).toBeNull();
    });
});
