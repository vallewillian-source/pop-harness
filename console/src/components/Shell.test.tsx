
import { afterEach, describe, expect, it } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { setLocale } from "../i18n";
import { SessionProvider } from "../session/Session";
import { FakeServer, apiError } from "../testing/server";
import { GuardChangesProvider } from "../components/GuardChanges";
import { Shell } from "../components/Shell";

const KEY_SESSION = "poph-console.sessao";

const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};

const TWO_ORGS = [
    { id: "org_1", name: "Old Shop", slug: "old-shop", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
];

const THREE_AGENTS = {
    items: [
        { id: "agt_1", name: "Attendant", org_id: "org_1" },
        { id: "agt_2", name: "Triage", org_id: "org_1" },
        { id: "agt_3", name: "Sales", org_id: "org_1" },
    ],
    next_cursor: null,
};

const AGENTS_WITH_STATUS = {
    items: [
        { id: "agt_1", name: "Attendant", org_id: "org_1", status: "active" },
        { id: "agt_2", name: "Triage", org_id: "org_1", status: "inactive" },
        { id: "agt_3", name: "Sales", org_id: "org_1", status: "archived" },
    ],
    next_cursor: null,
};

function prepareSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({ token: "pophg_teste", scope: "global", orgs: TWO_ORGS }),
    );
}

function build(path: string) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <SessionProvider>
                <GuardChangesProvider>
                    <Shell>
                        <p>Screen content</p>
                    </Shell>
                </GuardChangesProvider>
            </SessionProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    window.sessionStorage.removeItem(KEY_SESSION);
    window.localStorage.removeItem("poph-console.locale");
    setLocale("en-US");
});

describe("Console shell (HR-61)", () => {
    it("help button in the header opens the shortcuts modal", async () => {
        const user = userEvent.setup();
        prepareSession();
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();
        build("/orgs");

        await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));

        expect(await screen.findByRole("dialog", { name: "Console shortcuts" })).toBeInTheDocument();
    });

    it("shows the agent count of the open organization, with a single request while navigating", async () => {
        const user = userEvent.setup();
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/agents", { status: 200, body: THREE_AGENTS })
            .install();
        build("/orgs/org_1/structure");

        const agents = screen.getByRole("link", { name: /Agents/ });
        await waitFor(() => expect(agents).toHaveTextContent("3"));

        await user.click(screen.getByRole("link", { name: /Products and catalog/ }));
        await user.click(screen.getByRole("link", { name: /Agents/ }));
        expect(screen.getByRole("link", { name: /Agents/ })).toHaveTextContent("3");
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/agents")).toHaveLength(1);
    });

    it("lists the organization agents in the menu, with no second request", async () => {
        const user = userEvent.setup();
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/agents", {
                status: 200,
                body: AGENTS_WITH_STATUS,
            })
            .install();
        build("/orgs/org_1/structure");

        expect(await screen.findByRole("link", { name: /Attendant/ })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_1/instructions",
        );
        expect(screen.getByTitle("Active")).toHaveClass("poph-rail__agent-dot--active");
        expect(screen.getByTitle("Archived")).toHaveClass("poph-rail__agent-dot--idle");

        await user.click(screen.getByRole("link", { name: /Products and catalog/ }));
        await user.click(screen.getByRole("link", { name: /Agents/ }));
        expect(screen.getByRole("link", { name: /Sales/ })).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/agents")).toHaveLength(1);
    });

    it("with no open organization, the Agents item has no counter and makes no request", () => {
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .install();
        build("/orgs");

        const agents = screen.getByRole("button", { name: /Agents/ });
        expect(agents).not.toHaveTextContent(/\d/);
        expect(server.callsFor("GET", "/agents")).toHaveLength(0);
    });

    it("when the agent request fails, the item keeps no counter and the screen goes on", async () => {
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/agents", apiError(500, "internal", "test failure"))
            .install();
        build("/orgs/org_1/structure");

        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/agents")).toHaveLength(1),
        );
        await new Promise((resolver) => setTimeout(resolver, 20));

        expect(screen.getByRole("link", { name: /Agents/ })).not.toHaveTextContent(/\d/);
        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    });

    it("switches the shortcuts modal to en-US when clicking EN", async () => {
        const user = userEvent.setup();
        prepareSession();
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();
        build("/orgs");

        await user.click(screen.getByRole("button", { name: "English (United States)" }));
        await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));

        expect(
            await screen.findByRole("dialog", { name: "Console shortcuts" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Navigate between controls")).toBeInTheDocument();
        expect(screen.getByText("Space")).toBeInTheDocument();
    });
});
