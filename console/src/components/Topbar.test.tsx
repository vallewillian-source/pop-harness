
import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { useEffect } from "react";
import { setLocale } from "../i18n";
import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { GuardChangesProvider, useGuardChanges } from "../components/GuardChanges";
import { publishAgentModel } from "../components/agentModel";
import { Topbar } from "../components/Topbar";

const KEY_SESSION = "poph-console.sessao";

const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};

const THREE_ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "active" },
    { id: "org_3", name: "Sun Bakery", slug: "sun-bakery", status: "active" },
];

function prepareSession(token: string, scope: "global" | "org", orgs = THREE_ORGS.slice(0, 1)) {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({
            token,
            scope,
            orgs,
        }),
    );
}

function Probe() {
    const { pathname } = useLocation();
    return <span data-testid="path">{pathname}</span>;
}

function Dirty() {
    const { register } = useGuardChanges();
    useEffect(() => {
        register({ dirty: true, save: async () => true });
        return () => register(null);
    }, [register]);
    return null;
}

function build(
    path = "/orgs",
    options: { dirty?: boolean; withFieldExternal?: boolean } = {},
) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <SessionProvider>
                <GuardChangesProvider>
                    {options.withFieldExternal && <input aria-label="Field from another screen" />}
                    <Routes>
                        <Route
                            path="*"
                            element={
                                <Topbar orgs={[{ id: "org_1", name: "Old Market" }]} onOpenShortcuts={() => {}} />
                            }
                        />
                        <Route path="/login" element={<p>Login screen</p>} />
                    </Routes>
                    {options.dirty && <Dirty />}
                    <Probe />
                </GuardChangesProvider>
            </SessionProvider>
        </MemoryRouter>,
    );
}

function fieldSearch() {
    return screen.getByRole("combobox", { name: "Search organizations, screens, and commands" });
}

afterEach(() => {
    window.sessionStorage.removeItem(KEY_SESSION);
    window.localStorage.removeItem("poph-console.locale");
    setLocale("en-US");
});

describe("Topbar", () => {
    it("shows 'Global token' and the local address in the global session", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();

        expect(screen.getByText("Global token")).toBeInTheDocument();
        expect(screen.getByTitle(/^Local :\d+ · Global token/)).toBeInTheDocument();
        expect(screen.getByText("POP Harness")).toBeInTheDocument();
        expect(document.querySelector(".poph-topbar__monograma")).toBeNull();
    });

    it("shows 'Org token' with an organization token", () => {
        prepareSession("poph_org_teste", "org");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();

        expect(screen.getByText("Org token")).toBeInTheDocument();
        expect(screen.queryByText("Global token")).not.toBeInTheDocument();
    });

    it("shows 'Offline' when the health query fails", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().install();

        build();

        expect(await screen.findByText("Offline")).toBeInTheDocument();
        expect(screen.queryByText(/Engine:/)).not.toBeInTheDocument();
    });

    it("the sign-out button clears the session and goes to /login", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();

        await user.click(screen.getByRole("button", { name: "Sign out of Console" }));

        expect(await screen.findByText("Login screen")).toBeInTheDocument();
        expect(window.sessionStorage.getItem(KEY_SESSION)).toBeNull();
    });

    it("a trilha mostra 'Model and Jev' na aba model-jev", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build("/orgs/org_1/agents/agt_1/model-jev");

        expect(screen.getByText("Model and Jev")).toBeInTheDocument();
    });

    it("does not render the 'DEV LOCAL' badge anymore", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();

        expect(screen.queryByText("DEV LOCAL")).not.toBeInTheDocument();
    });
});

describe("quick organization search (RL-04)", () => {
    it("the field has a real accessible name", () => {
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();

        expect(fieldSearch()).toBeInTheDocument();
    });

    it("Ctrl+K focuses the search field", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.keyboard("{Control>}k{/Control}");

        expect(fieldSearch()).toHaveFocus();
    });

    it("⌘K (Meta+K) also focuses the search field", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.keyboard("{Meta>}k{/Meta}");

        expect(fieldSearch()).toHaveFocus();
    });

    it("the shortcut does not hijack the combination when focus is on another text field", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build("/orgs", { withFieldExternal: true });
        const other = screen.getByRole("textbox", { name: "Field from another screen" });
        await user.click(other);
        await user.keyboard("{Control>}k{/Control}");

        expect(other).toHaveFocus();
        expect(fieldSearch()).not.toHaveFocus();
    });

    it("filters by name and by slug, with no accent and no case", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.click(fieldSearch());

        await user.type(fieldSearch(), "CLINIC");
        let list = screen.getByRole("listbox", { name: "Search results" });
        expect(within(list).getAllByRole("option")).toHaveLength(1);
        expect(within(list).getByText("New Clinic")).toBeInTheDocument();

        await user.clear(fieldSearch());
        await user.type(fieldSearch(), "OLD-MARK");
        list = screen.getByRole("listbox", { name: "Search results" });
        expect(within(list).getAllByRole("option")).toHaveLength(1);
        expect(within(list).getByText("Old Market")).toBeInTheDocument();
    });

    it("arrows choose the organization and Enter opens /orgs/:id", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.type(fieldSearch(), "e");
        const group = screen.getByRole("group", { name: "Organizations" });
        const options = within(group).getAllByRole("option");
        expect(options).toHaveLength(3);
        expect(options[0]).toHaveAttribute("aria-selected", "true");

        await user.keyboard("{ArrowDown}");
        expect(within(group).getAllByRole("option")[1]).toHaveAttribute("aria-selected", "true");

        await user.keyboard("{Enter}");
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_2");
    });

    it("Enter with unsaved changes opens the warning and does not leave the screen", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build("/orgs", { dirty: true });
        await user.type(fieldSearch(), "sun");
        await user.keyboard("{Enter}");

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs");
        expect(screen.getByDisplayValue("sun")).toBeInTheDocument();
    });

    it("Esc clears the field and closes the list", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.type(fieldSearch(), "old");
        expect(screen.getByRole("listbox")).toBeInTheDocument();

        await user.keyboard("{Escape}");

        expect(fieldSearch()).toHaveValue("");
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
        expect(screen.queryByText(/Nothing found/)).not.toBeInTheDocument();
    });

    it("with no result shows 'Nothing found'", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build();
        await user.type(fieldSearch(), "zzzz");

        expect(screen.getByText("Nothing found for “zzzz”")).toBeInTheDocument();
        expect(screen.queryByRole("option")).not.toBeInTheDocument();
    });
});

describe("global search, version and instance state (CF-04)", () => {
    const HEALTH_VERSION = { ...HEALTH, version: "0.1.0" };

    afterEach(() => {
        vi.unstubAllGlobals();
        Reflect.deleteProperty(navigator, "clipboard");
    });

    it("shows the instance version chip next to the brand", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();

        expect(await screen.findByText("v0.1.0")).toBeInTheDocument();
    });

    it("shows 'Engine: 200 OK · 125 MB' with the memory read from /metrics", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION })
            .respond("GET", "/metrics", {
                status: 200,
                text: "# TYPE poph_process_memory_bytes gauge\npoph_process_memory_bytes 131072000\n",
            })
            .install();

        build();

        expect(await screen.findByText("Engine: 200 OK · 125 MB")).toBeInTheDocument();
    });

    it("without the memory, shows only 'Engine: 200 OK' (no invented MB)", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();

        expect(await screen.findByText("Engine: 200 OK")).toBeInTheDocument();
        expect(screen.queryByText(/MB/)).not.toBeInTheDocument();
    });

    it("a 503 health appears as 'degraded', not as 'Offline'", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer()
            .respond("GET", "/healthz", { status: 503, body: { ...HEALTH_VERSION, status: "degraded" } })
            .install();

        build();

        expect(await screen.findByText("Engine: 503 · degraded")).toBeInTheDocument();
        expect(screen.queryByText("Offline")).not.toBeInTheDocument();
    });

    it("groups the result into Organizations, Screens and poph commands", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();
        await user.type(fieldSearch(), "organiz");

        expect(screen.queryByRole("group", { name: "Organizations" })).not.toBeInTheDocument();
        expect(screen.getByRole("group", { name: "Screens" })).toBeInTheDocument();
        expect(screen.getByRole("group", { name: "poph commands" })).toBeInTheDocument();
    });

    it("a menu screen only appears in the search when the organization is open in the URL", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build("/orgs/org_2/structure");
        await user.type(fieldSearch(), "products");

        const view = screen.getByRole("option", { name: /Products and catalog/ });
        expect(view).toBeInTheDocument();
        await user.click(view);
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_2/products");
    });

    it("with no organization open, the screens that require one do not appear", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build("/orgs");
        await user.type(fieldSearch(), "products");

        expect(screen.queryByRole("option", { name: /Products and catalog/ })).not.toBeInTheDocument();
        expect(screen.getByText("Nothing found for “products”")).toBeInTheDocument();
    });

    it("Enter on a command copies the text and says it was copied", async () => {
        const user = userEvent.setup();
        const copy = vi.fn().mockResolvedValue(undefined);
        Object.defineProperty(navigator, "clipboard", {
            value: { writeText: copy },
            configurable: true,
        });
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();
        await user.type(fieldSearch(), "doctor");
        expect(screen.getByRole("group", { name: "poph commands" })).toBeInTheDocument();
        await user.keyboard("{Enter}");

        expect(copy).toHaveBeenCalledWith("poph doctor");
        expect(await screen.findByText("Command copied: poph doctor")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs");
    });

    it("with no clipboard, the command appears in the warning to copy by hand", async () => {
        const user = userEvent.setup();
        Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();
        await user.type(fieldSearch(), "doctor");
        await user.keyboard("{Enter}");

        expect(await screen.findByText("Could not copy. Command: poph doctor")).toBeInTheDocument();
    });

    it("Enter on an organization still opens /orgs/:id from the global search", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_VERSION }).install();

        build();
        await user.type(fieldSearch(), "sun");
        await user.keyboard("{Enter}");

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_3");
    });
});

describe("assistant view header (CF-10)", () => {
    const HEALTH_OK = { ...HEALTH, version: "0.1.0" };

    it("the assistant view search uses the contextual placeholder", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_ctx/instructions");

        expect(fieldSearch()).toHaveAttribute(
            "placeholder",
            "Search instructions, parameters, or turns for this assistant…",
        );
    });

    it("the assistant view search opens the assistant tab through the real route", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_busca/instructions");
        await user.type(fieldSearch(), "routing");

        const tab = screen.getByRole("option", { name: "Routing & Skills" });
        await user.click(tab);

        expect(screen.getByTestId("path")).toHaveTextContent(
            "/orgs/org_1/agents/agt_busca/routing",
        );
    });

    it("the assistant view search lists the six tabs with a route", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_abas/instructions");
        await user.type(fieldSearch(), "s");

        const group = screen.getByRole("group", { name: "Screens" });
        const labels = within(group)
            .getAllByRole("option")
            .map((option) => option.textContent);

        expect(labels).toEqual(
            expect.arrayContaining([
                "Instructions & Prompts",
                "Knowledge Base",
                "Assistant Files",
                "Routing & Skills",
                "Model & Parameters (Jev)",
                "Test Chat",
            ]),
        );
        expect(labels).not.toContain("Turn Inspection");
    });

    it("outside the assistant view the search stays global", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/structure");

        expect(fieldSearch()).toHaveAttribute(
            "placeholder",
            "Search organizations, routes, or global commands…",
        );
    });

    it("the organization search does not offer the assistant tabs", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/structure");
        await user.type(fieldSearch(), "knowledge");

        expect(screen.queryByRole("option", { name: /Knowledge Base/ })).not.toBeInTheDocument();
        expect(screen.getByText("Nothing found for “knowledge”")).toBeInTheDocument();
    });

    it("the chip shows the open assistant model and the instance health", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();
        publishAgentModel("agt_chip", "gemini-3.8-flash");

        build("/orgs/org_1/agents/agt_chip/instructions");

        expect(await screen.findByText("Model: gemini-3.8-flash")).toBeInTheDocument();
        expect(screen.getByText("200 OK")).toBeInTheDocument();
    });

    it("with no model published the chip shows the instance default", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_without_model/instructions");

        expect(await screen.findByText("Instance default")).toBeInTheDocument();
    });

    it("the chip warns when the instance answers 503", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer()
            .respond("GET", "/healthz", { status: 503, body: { ...HEALTH_OK, status: "degraded" } })
            .install();
        publishAgentModel("agt_degradado", "gemini-3.8-flash");

        build("/orgs/org_1/agents/agt_degradado/instructions");

        expect(await screen.findByText("503 · degraded")).toBeInTheDocument();
        expect(screen.getByText("Model: gemini-3.8-flash")).toHaveClass("poph-topbar__state-text");
    });

    it("the chip warns when the instance does not answer", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().install();
        publishAgentModel("agt_no_connection", "gemini-3.8-flash");

        build("/orgs/org_1/agents/agt_no_connection/instructions");

        expect(await screen.findByText("offline")).toBeInTheDocument();
    });

    it("in the assistant view the sign-out button appears with the text 'Sign out'", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_sair/instructions");

        const button = screen.getByRole("button", { name: "Sign out of Console" });
        expect(within(button).getByText("Sign out")).toBeInTheDocument();
    });

    it("outside the assistant view the sign-out button stays icon only", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/structure");

        expect(screen.getByRole("button", { name: "Sign out of Console" })).toBeInTheDocument();
        expect(screen.queryByText("Sign out")).not.toBeInTheDocument();
    });
});

describe("assistant view header without the token badge and with a short trail (CF-11)", () => {
    const HEALTH_OK = { ...HEALTH, version: "0.1.0" };

    it("in the assistant view the token badge goes away and the scope stays only in the chip hint", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_selo/instructions");

        expect(await screen.findByText("Instance default")).toBeInTheDocument();
        expect(screen.queryByText("Global token")).not.toBeInTheDocument();
        expect(screen.queryByText("Org token")).not.toBeInTheDocument();
        expect(screen.getByTitle(/^Local :\d+ · Global token/)).toBeInTheDocument();
    });

    it("in the assistant view with an organization token the badge also goes away", async () => {
        prepareSession("poph_org_teste", "org");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_selo_org/instructions");

        expect(await screen.findByText("Instance default")).toBeInTheDocument();
        expect(screen.queryByText("Org token")).not.toBeInTheDocument();
    });

    it("outside the assistant view the token badge stays", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/structure");

        expect(screen.getByText("Global token")).toBeInTheDocument();
    });

    it("the assistant view trail has three steps, without Organizations and without Assistants", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents/agt_trilha/instructions");

        const steps = [...document.querySelectorAll(".poph-topbar__step")];
        expect(steps.map((step) => step.textContent?.replace("/", "").trim())).toEqual([
            "Old Market",
            "Assistant",
            "Instructions",
        ]);
        expect(screen.queryByText("Organizations")).not.toBeInTheDocument();
        expect(screen.queryByText("Assistants")).not.toBeInTheDocument();
    });

    it("in the organization assistants list the trail stays as it was", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        build("/orgs/org_1/agents");

        const steps = [...document.querySelectorAll(".poph-topbar__step")];
        expect(steps.map((step) => step.textContent?.replace("/", "").trim())).toEqual([
            "Organizations",
            "Old Market",
            "Assistants",
        ]);
    });
});

describe("three-step assistant trail at 1280 (CF-11 round 1)", () => {
    const HEALTH_OK = { ...HEALTH, version: "0.1.0" };

    it("in the assistant view the header and the trail carry the --agent mark", async () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        const { container } = build("/orgs/org_1/agents/agt_largura/instructions");

        expect(await screen.findByText("Instance default")).toBeInTheDocument();
        expect(container.querySelector("header.poph-topbar")).toHaveClass("poph-topbar--agent");
        expect(container.querySelector("nav.poph-topbar__trail")).toHaveClass(
            "poph-topbar__trail--agent",
        );
    });

    it("on the organization route neither the header nor the trail carries the mark", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        const { container } = build("/orgs/org_1/structure");

        expect(container.querySelector("header.poph-topbar")).not.toHaveClass("poph-topbar--agent");
        expect(container.querySelector("nav.poph-topbar__trail")).not.toHaveClass(
            "poph-topbar__trail--agent",
        );
    });

    it("in the organization assistant list the trail also stays without the mark", () => {
        prepareSession("pophg_teste", "global");
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH_OK }).install();

        const { container } = build("/orgs/org_1/agents");

        expect(container.querySelector("nav.poph-topbar__trail")).not.toHaveClass(
            "poph-topbar__trail--agent",
        );
    });
});

describe("Topbar labels", () => {
    it("switches the Topbar, the global search and the unsaved guard", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", THREE_ORGS);
        new FakeServer().respond("GET", "/healthz", { status: 200, body: HEALTH }).install();

        build("/orgs", { dirty: true });

        await user.click(
            screen.getByRole("button", { name: "EN — English (United States)" }),
        );

        expect(screen.getByText("Global token")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Sign out of Console" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Keyboard shortcuts" })).toBeInTheDocument();
        expect(window.localStorage.getItem("poph-console.locale")).toBe("en-US");

        const searchInput = screen.getByRole("combobox", {
            name: "Search organizations, screens, and commands",
        });
        await user.type(searchInput, "Starts");
        expect(screen.getByRole("group", { name: "poph commands" })).toBeInTheDocument();
        expect(screen.getByText("Starts the instance HTTP server")).toBeInTheDocument();

        await user.clear(searchInput);
        await user.type(searchInput, "sun");
        await user.keyboard("{Enter}");

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Discard changes" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save and leave" })).toBeInTheDocument();
    });
});
