
import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { setLocale } from "../i18n";
import { SessionProvider } from "../session/Session";
import { FakeServer, apiError } from "../testing/server";
import { GuardChangesProvider } from "../components/GuardChanges";
import { Shell } from "../components/Shell";
import { Shell as ConsoleShell } from "./shell/Shell";
import { THEME_STORAGE_KEY, ThemeProvider } from "../ui/theme";

vi.mock("../hooks/useOrgEvents", () => ({
    useOrgEvents: () => ({
        events: [],
        lastEventId: null,
        unread: {},
        unreadTotal: 0,
        status: "idle",
        error: null,
        resetUnread: () => undefined,
        seedUnread: () => undefined,
    }),
}));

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

const ORG = { id: "org_1", name: "Old Shop", slug: "old-shop", status: "active" };

function prepareOrgServer() {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/integrations", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .install();
}

function ConsolePath() {
    const { pathname } = useLocation();
    return <span data-testid="console-path">{pathname}</span>;
}

function buildConsole(path: string) {
    window.localStorage.setItem("poph-console.rail", "expanded");
    return render(
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <SessionProvider>
                    <GuardChangesProvider>
                        <ConsoleShell>
                            <p>Screen content</p>
                        </ConsoleShell>
                        <ConsolePath />
                    </GuardChangesProvider>
                </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    window.sessionStorage.removeItem(KEY_SESSION);
    window.localStorage.removeItem("poph-console.locale");
    window.localStorage.removeItem("poph-console.rail");
    window.localStorage.removeItem(THEME_STORAGE_KEY);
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

    it("shows the assistant count of the open organization, with a single request while navigating", async () => {
        const user = userEvent.setup();
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .respond("GET", "/admin/v1/orgs/org_1/agents", { status: 200, body: THREE_AGENTS })
            .install();
        build("/orgs/org_1/structure");

        const agents = screen.getByRole("link", { name: /Assistants/ });
        await waitFor(() => expect(agents).toHaveTextContent("3"));

        await user.click(screen.getByRole("link", { name: /Products and catalog/ }));
        await user.click(screen.getByRole("link", { name: /Assistants/ }));
        expect(screen.getByRole("link", { name: /Assistants/ })).toHaveTextContent("3");
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/agents")).toHaveLength(1);
    });

    it("lists the organization assistants in the menu, with no second request", async () => {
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
        await user.click(screen.getByRole("link", { name: /Assistants/ }));
        expect(screen.getByRole("link", { name: /Sales/ })).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/agents")).toHaveLength(1);
    });

    it("with no open organization, the Assistants item has no counter and makes no request", () => {
        prepareSession();
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH })
            .install();
        build("/orgs");

        const agents = screen.getByRole("button", { name: /Assistants/ });
        expect(agents).not.toHaveTextContent(/\d/);
        expect(server.callsFor("GET", "/agents")).toHaveLength(0);
    });

    it("when the assistant request fails, the item keeps no counter and the screen goes on", async () => {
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

        expect(screen.getByRole("link", { name: /Assistants/ })).not.toHaveTextContent(/\d/);
        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Keyboard shortcuts" })).toBeInTheDocument();
    });

    it("switches the shortcuts modal to en-US when clicking EN", async () => {
        const user = userEvent.setup();
        prepareSession();
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();
        build("/orgs");

        await user.click(screen.getByRole("button", { name: "EN — English (United States)" }));
        await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));

        expect(
            await screen.findByRole("dialog", { name: "Console shortcuts" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Navigate between controls")).toBeInTheDocument();
        expect(screen.getByText("Space")).toBeInTheDocument();
    });
});

describe("organisation shell without topbar (CS-03)", () => {
    it("renders the panel first and no header", async () => {
        prepareSession();
        prepareOrgServer();
        const { container } = buildConsole("/orgs/org_1/structure");

        expect(container.querySelector(".poph-topbar-app")).toBeNull();
        expect(screen.getByRole("navigation")).toBeInTheDocument();
        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect((await screen.findAllByText("Old Shop")).length).toBeGreaterThan(0);
    });

    it("focuses the panel search with Ctrl K and Enter navigates", async () => {
        const user = userEvent.setup();
        prepareSession();
        prepareOrgServer();
        buildConsole("/orgs/org_1/structure");

        fireEvent.keyDown(window, { key: "k", ctrlKey: true });
        const palette = screen.getByRole("dialog", {
            name: "Search organizations, screens, and commands",
        });
        const field = within(palette).getByRole("combobox");
        expect(field).toHaveFocus();

        fireEvent.change(field, { target: { value: "products" } });
        expect(await screen.findByRole("option", { name: "Catalog" })).toBeInTheDocument();
        await user.keyboard("{Enter}");

        await waitFor(() =>
            expect(screen.getByTestId("console-path")).toHaveTextContent("/orgs/org_1/products"),
        );
    });

    it("opens the drawer from the mobile bar and closes it with Esc", async () => {
        const user = userEvent.setup();
        prepareSession();
        prepareOrgServer();
        const { container } = buildConsole("/orgs/org_1/structure");

        const trigger = screen.getByRole("button", { name: "Open navigation" });
        await user.click(trigger);

        expect(container.querySelector(".poph-app__body")).toHaveClass(
            "poph-app__body--nav-open",
        );
        expect(screen.getByRole("button", { name: "Close navigation" })).toBeInTheDocument();

        await user.keyboard("{Escape}");

        expect(container.querySelector(".poph-app__body")).not.toHaveClass(
            "poph-app__body--nav-open",
        );
        expect(trigger).toHaveFocus();
    });

    it("closes the drawer when the backdrop is clicked", async () => {
        const user = userEvent.setup();
        prepareSession();
        prepareOrgServer();
        const { container } = buildConsole("/orgs/org_1/structure");

        await user.click(screen.getByRole("button", { name: "Open navigation" }));
        await user.click(screen.getByRole("button", { name: "Close navigation" }));

        expect(container.querySelector(".poph-app__body")).not.toHaveClass(
            "poph-app__body--nav-open",
        );
    });

    it("opens the account menu from the panel card, with the role line", async () => {
        const user = userEvent.setup();
        prepareSession();
        prepareOrgServer();
        buildConsole("/orgs/org_1/structure");

        expect(screen.getByText("Global token · Available")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Account · Account menu" }));

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });

    it("keeps the global shell header without an empty search container", () => {
        prepareSession();
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();
        const { container } = buildConsole("/orgs");

        expect(container.querySelector(".poph-topbar-app")).not.toBeNull();
        expect(container.querySelector(".poph-topbar-app__search")).toBeNull();
        expect(screen.getByText("Companies")).toBeInTheDocument();
    });
});
