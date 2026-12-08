
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { useEffect } from "react";
import { NavItemEntry, Rail } from "../components/Rail";
import type { Agent } from "../api/agents";
import {
    ITEMS_NAVIGATION,
    ITEMS_COCKPIT_AGENT,
    type ContextNavigation,
    type ItemNavigation,
} from "../components/navigation";
import { GuardChangesProvider, useGuardChanges } from "../components/GuardChanges";
import { SessionProvider } from "../session/Session";
import { FakeServer, apiError } from "../testing/server";
import AppSource from "../App.tsx?raw";

const stateHealth = vi.hoisted(() => ({
    current: {
        health: { version: "0.9.1" } as { version: string } | null,
        disconnected: false,
        degraded: false,
    },
}));
vi.mock("./health", () => ({ useHealth: () => stateHealth.current }));

const KEY_SESSION = "poph-console.sessao";
const CONTEXT_EMPTY: ContextNavigation = { orgId: null, agentId: null, totalOrgs: null };

function item(label: string): ItemNavigation {
    const finding = ITEMS_NAVIGATION.find((candidate) => candidate.caption === label);
    if (!finding) throw new Error(`missing navigation item: ${label}`);
    return finding;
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

function prepareSession(
    scope: "global" | "org",
    orgs: { id: string; name: string; slug?: string; status?: string }[],
) {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({
            token: scope === "org" ? "poph_teste" : "pophg_teste",
            scope,
            orgs,
        }),
    );
}

function buildRail(
    path: string,
    options: {
        dirty?: boolean;
        onOpenShortcuts?: () => void;
        agents?: Agent[];
        compact?: boolean;
    } = {},
) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <SessionProvider>
                <GuardChangesProvider>
                    <Rail
                        onOpenShortcuts={options.onOpenShortcuts ?? (() => {})}
                        agents={options.agents}
                        compact={options.compact}
                    />
                    {options.dirty && <Dirty />}
                    <Probe />
                </GuardChangesProvider>
            </SessionProvider>
        </MemoryRouter>,
    );
}

const TWO_ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
    { id: "org_2", name: "New Clinic", slug: "new-clinic", status: "inactive" },
];

beforeEach(() => {
    window.sessionStorage.clear();
});

afterEach(() => {
    window.sessionStorage.clear();
    vi.unstubAllGlobals();
});

describe("navigation list", () => {
    it("has the PRD groups and items, in the drawing order", () => {
        expect(ITEMS_NAVIGATION.map((entry) => entry.caption)).toEqual([
            "Organizations",
            "Structure",
            "Products and catalog",
            "Assistants",
            "Model and Jev",
            "Turn inspection",
            "Test chat",
            "WhatsApp and channels",
            "Matrix (Element)",
            "Plugins and extensions",
            "Instance health",
        ]);
    });

    it("no longer has Cluster or Import / export", () => {
        const labels = ITEMS_NAVIGATION.map((entry) => entry.caption);
        expect(labels).not.toContain("Cluster");
        expect(labels).not.toContain("Importar / exportar");
    });

    it("agrupa os itens em TENANTS E RECURSOS, RUNTIME E MOTOR e SISTEMA", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        expect(screen.getByText("TENANTS AND RESOURCES")).toBeInTheDocument();
        expect(screen.getByText("RUNTIME AND ENGINE")).toBeInTheDocument();
        expect(screen.getByText("SYSTEM")).toBeInTheDocument();
        expect(screen.queryByText("Cluster")).toBeNull();
        expect(screen.queryByText("Importar / exportar")).toBeNull();
    });
});

describe("itens do menu", () => {
    it("disables an item that requires an organization when there is none in the URL", () => {
        render(
            <MemoryRouter>
                <NavItemEntry item={item("Structure")} context={CONTEXT_EMPTY} />
            </MemoryRouter>,
        );

        expect(screen.queryByRole("link", { name: /Structure/ })).toBeNull();
        const button = screen.getByRole("button", { name: /Structure/ });
        expect(button).toBeDisabled();
        expect(button).not.toHaveTextContent("coming soon");
    });

    it("becomes a link to the organization route when it is in the URL", () => {
        const cases: [string, string][] = [
            ["Structure", "/orgs/org_1/structure"],
            ["Products and catalog", "/orgs/org_1/products"],
            ["Assistants", "/orgs/org_1/agents"],
        ];
        for (const [label, route] of cases) {
            const rendered = render(
                <MemoryRouter>
                    <NavItemEntry
                        item={item(label)}
                        context={{ orgId: "org_1", agentId: null, totalOrgs: null }}
                    />
                </MemoryRouter>,
            );
            expect(screen.getByRole("link", { name: label })).toHaveAttribute("href", route);
            rendered.unmount();
        }
    });

    it("Model and Jev stays disabled with no assistant in the URL", () => {
        render(
            <MemoryRouter>
                <NavItemEntry
                    item={item("Model and Jev")}
                    context={{ orgId: "org_1", agentId: null, totalOrgs: null }}
                />
            </MemoryRouter>,
        );

        expect(screen.queryByRole("link", { name: /Model and Jev/ })).toBeNull();
        expect(screen.getByRole("button", { name: /Model and Jev/ })).toBeDisabled();
    });

    it("Model and Jev with an assistant in the URL is a link to the real assistant tab", () => {
        render(
            <MemoryRouter>
                <NavItemEntry
                    item={item("Model and Jev")}
                    context={{ orgId: "org_1", agentId: "agt_1", totalOrgs: null }}
                />
            </MemoryRouter>,
        );

        expect(screen.getByRole("link", { name: "Model and Jev" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_1/model-jev",
        );
    });

    it("an item with no requirement stays a link with no organization open", () => {
        render(
            <MemoryRouter>
                <NavItemEntry item={item("Organizations")} context={CONTEXT_EMPTY} />
            </MemoryRouter>,
        );

        expect(screen.getByRole("link", { name: /Organizations/ })).toHaveAttribute("href", "/orgs");
    });

    it("a coming-soon item does not navigate even with an organization open", async () => {
        const user = userEvent.setup();
        render(
            <MemoryRouter initialEntries={["/orgs/org_1"]}>
                <NavItemEntry
                    item={item("Plugins and extensions")}
                    context={{ orgId: "org_1", agentId: null, totalOrgs: null }}
                />
                <Probe />
            </MemoryRouter>,
        );

        expect(screen.queryByRole("link", { name: /Plugins and extensions/ })).toBeNull();
        const button = screen.getByRole("button", { name: /Plugins and extensions/ });
        expect(button).toBeDisabled();
        expect(button).toHaveTextContent("coming soon");

        await user.click(button);
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1");
    });

    it("the Organizations counter shows the session total", () => {
        render(
            <MemoryRouter>
                <NavItemEntry
                    item={item("Organizations")}
                    context={{ orgId: null, agentId: null, totalOrgs: 7 }}
                />
            </MemoryRouter>,
        );

        expect(screen.getByRole("link", { name: /Organizations/ })).toHaveTextContent("7");
    });
});

describe("CN-02: assistentes sob o item Assistentes", () => {
    function agent(partial: Partial<Agent> & Pick<Agent, "id" | "name">): Agent {
        return {
            org_id: "org_1",
            slug: partial.id,
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            ...partial,
        };
    }

    const AGENTS = [
        agent({ id: "agt_1", name: "Attendant", slug: "atendente", status: "active" }),
        agent({ id: "agt_2", name: "Patinhas", slug: "patinhas", status: "inactive" }),
        agent({ id: "agt_3", name: "Archived", slug: "arquivado", status: "archived" }),
    ];

    it("lists the organization assistants right below Assistants, with the status dot", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { agents: AGENTS });

        expect(screen.getByRole("link", { name: /Attendant/ })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_1/instructions",
        );
        expect(screen.getByRole("link", { name: /Patinhas/ })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_2/instructions",
        );
        expect(screen.getByRole("link", { name: /Archived/ })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_3/instructions",
        );
    });

    it("the dot is green on the active assistant and grey on the others, with the status in the title", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { agents: AGENTS });

        expect(screen.getByTitle("Active")).toHaveClass("poph-rail__agent-dot--active");
        expect(screen.getByTitle("Inactive")).toHaveClass("poph-rail__agent-dot--idle");
        expect(screen.getByTitle("Archived")).toHaveClass("poph-rail__agent-dot--idle");
        expect(screen.getByLabelText("Active")).toBe(screen.getByTitle("Active"));
    });

    it("an unknown status falls back to grey with its own text", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", {
            agents: [agent({ id: "agt_4", name: "Novo", status: "paused" })],
        });

        expect(screen.getByTitle("paused")).toHaveClass("poph-rail__agent-dot--idle");
    });

    it("clicking the assistant goes straight to its Instructions", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { agents: AGENTS });

        await user.click(screen.getByRole("link", { name: /Patinhas/ }));

        expect(screen.getByTestId("path")).toHaveTextContent(
            "/orgs/org_1/agents/agt_2/instructions",
        );
    });

    it("in focus mode the menu does not list the assistants", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { agents: AGENTS, compact: true });

        expect(screen.queryByRole("link", { name: /Attendant/ })).toBeNull();
        expect(screen.queryByTitle("Active")).toBeNull();
    });

    it("an organization with no assistants keeps the Assistants item and creates no subitem", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { agents: [] });

        expect(screen.getByRole("link", { name: "Assistants" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents",
        );
        expect(screen.queryByTitle("Active")).toBeNull();
    });

    it("with no organization open, the menu lists no assistants", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs", { agents: AGENTS });

        expect(screen.queryByRole("link", { name: /Attendant/ })).toBeNull();
    });
});

describe("Instance health (HR-48a)", () => {
    it("with an organization in the URL, it is a link to the operation screen, with no 'coming soon'", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        const link = screen.getByRole("link", { name: /Instance health/ });
        expect(link).toHaveAttribute("href", "/orgs/org_1/operacao");
        expect(link).not.toHaveTextContent("coming soon");
    });

    it("with no organization in the URL, it stays disabled with the reason, with no 'coming soon'", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        const button = screen.getByRole("button", { name: /Instance health/ });
        expect(button).toBeDisabled();
        expect(button).not.toHaveTextContent("coming soon");
    });
});

describe("items with no screen yet show 'coming soon'", () => {
    it("with an organization in the URL, Structure, Products and Assistants are links with no 'coming soon'", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        for (const label of ["Structure", "Products and catalog", "Assistants"]) {
            const link = screen.getByRole("link", { name: label });
            expect(link).not.toHaveTextContent("coming soon");
        }
    });

    it("with an assistant in the URL, Test chat is a link to the assistant tab, with no 'coming soon'", () => {
        render(
            <MemoryRouter>
                <NavItemEntry
                    item={item("Test chat")}
                    context={{ orgId: "org_1", agentId: "agt_1", totalOrgs: null }}
                />
            </MemoryRouter>,
        );

        const link = screen.getByRole("link", { name: "Test chat" });
        expect(link).toHaveAttribute("href", "/orgs/org_1/agents/agt_1/test-chat");
        expect(link).not.toHaveTextContent("coming soon");
    });

    it("with an assistant in the URL, Model and Jev is a link with no 'coming soon'", () => {
        render(
            <MemoryRouter>
                <NavItemEntry
                    item={item("Model and Jev")}
                    context={{ orgId: "org_1", agentId: "agt_1", totalOrgs: null }}
                />
            </MemoryRouter>,
        );

        const link = screen.getByRole("link", { name: "Model and Jev" });
        expect(link).toHaveAttribute("href", "/orgs/org_1/agents/agt_1/model-jev");
        expect(link).not.toHaveTextContent("coming soon");
    });

    it("with no organization in the URL, the items that depend on it stay disabled, with no 'coming soon' and with the reason", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        for (const label of [
            "Structure",
            "Products and catalog",
            "Assistants",
            "Model and Jev",
            "Test chat",
            "Instance health",
            "Matrix (Element)",
        ]) {
            const button = screen.getByRole("button", { name: new RegExp(label.replace(/[()]/g, "\\$&")) });
            expect(button).toBeDisabled();
            expect(button).not.toHaveTextContent("coming soon");
        }
        expect(screen.getAllByTitle("Requires an open organization")).toHaveLength(7);
    });

    it("with an organization but no assistant, Model and Jev stays disabled with the assistant reason", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        const button = screen.getByRole("button", { name: /Model and Jev/ });
        expect(button).toBeDisabled();
        expect(button).not.toHaveTextContent("coming soon");
        const reasons = screen.getAllByTitle("Requires an open assistant");
        expect(reasons.some((reason) => reason.contains(button))).toBe(true);
    });

    it("coming-soon items stay disabled and with 'coming soon', even with an organization open", () => {
        for (const label of [
            "Turn inspection",
            "WhatsApp and channels",
            "Plugins and extensions",
        ]) {
            const rendered = render(
                <MemoryRouter>
                    <NavItemEntry
                        item={item(label)}
                        context={{ orgId: "org_1", agentId: "agt_1", totalOrgs: null }}
                    />
                </MemoryRouter>,
            );
            const button = screen.getByRole("button", {
                name: new RegExp(label.replace(/[()]/g, "\\$&")),
            });
            expect(button).toBeDisabled();
            expect(button).toHaveTextContent("coming soon");
            rendered.unmount();
        }
    });
});

describe("menu mounted with the session", () => {
    it("with no org in the URL, Structure, Products and catalog, Assistants and Model and Jev stay disabled", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        for (const label of ["Structure", "Products and catalog", "Assistants", "Model and Jev", "Test chat"]) {
            expect(screen.getByRole("button", { name: new RegExp(label.replace(/[()]/g, "\\$&")) })).toBeDisabled();
        }
    });

    it("with an org in the URL, the organization links point to the right route", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        expect(screen.getByRole("link", { name: "Structure" })).toHaveAttribute(
            "href",
            "/orgs/org_1/structure",
        );
        expect(screen.getByRole("link", { name: "Products and catalog" })).toHaveAttribute(
            "href",
            "/orgs/org_1/products",
        );
        expect(screen.getByRole("link", { name: "Assistants" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents",
        );
    });

    it("with an assistant in the URL, the rail is the assistant cockpit, not the organization groups", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/agents/agt_1/instructions");

        expect(screen.getByRole("link", { name: "Model & Parameters (Jev)" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents/agt_1/model-jev",
        );
        expect(screen.queryByText("TENANTS AND RESOURCES")).toBeNull();
    });

    it("with an organization open the menu has no Organizations and the active item is the screen one", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        expect(screen.getByRole("link", { name: "Structure" })).toHaveAttribute(
            "aria-current",
            "page",
        );
        expect(screen.queryByRole("link", { name: /^Organizações/ })).toBeNull();
    });

    it("marks Organizations when the screen is the list", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        expect(screen.getByRole("link", { name: /Organizations/ })).toHaveAttribute(
            "aria-current",
            "page",
        );
    });

    it("shows the session organization total in the counter", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        expect(screen.getByRole("link", { name: /Organizations/ })).toHaveTextContent("2");
    });

    it("the selector shows the open organization and lists the ones the token sees, with Manage Organizations", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        const selector = screen.getByRole("combobox", { name: "Organization: Old Market" });
        expect(selector).toHaveTextContent("Old Market");
        expect(screen.queryByRole("listbox")).toBeNull();

        await user.click(selector);

        expect(screen.getByRole("listbox", { name: "Available organizations" })).toBeInTheDocument();
        expect(
            screen.getAllByRole("option")[0],
        ).toHaveAccessibleName(/Manage Organizations/);
        expect(screen.getByRole("option", { name: /Old Market/ })).toHaveAttribute(
            "aria-current",
            "true",
        );
        expect(screen.getByRole("option", { name: /New Clinic/ })).toBeInTheDocument();
    });

    it("on the organization list, the top is the cluster chip — not the combobox", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs");

        const chip = screen.getByText("POP Harness Cluster");
        expect(chip).toBeInTheDocument();
        expect(chip.closest(".poph-rail__cluster")).toHaveAttribute(
            "title",
            "POP Harness Cluster · instance responding",
        );
        expect(screen.queryByRole("combobox")).toBeNull();
    });

    it("with an organization open, the top is the selector combobox again", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        expect(screen.getByRole("combobox", { name: "Organization: Old Market" })).toBeInTheDocument();
        expect(screen.queryByText("POP Harness Cluster")).toBeNull();
    });

    it("the chip dot follows the health: green responding, red degraded or offline", () => {
        prepareSession("global", TWO_ORGS);

        const point = () => {
            const { container, unmount } = buildRail("/orgs");
            const finding = container.querySelector(".poph-rail__cluster-point");
            const cssClass = finding?.className ?? "";
            unmount();
            return { cssClass, title: finding?.closest(".poph-rail__cluster")?.getAttribute("title") };
        };

        stateHealth.current = { health: { version: "0.9.1" }, disconnected: false, degraded: false };
        expect(point()).toEqual({
            cssClass: "poph-rail__cluster-point",
            title: "POP Harness Cluster · instance responding",
        });

        stateHealth.current = { health: null, disconnected: false, degraded: true };
        expect(point().title).toBe("POP Harness Cluster · instance degraded");
        expect(point().cssClass).toContain("poph-rail__cluster-point--alert");

        stateHealth.current = { health: null, disconnected: true, degraded: false };
        expect(point().title).toBe("POP Harness Cluster · no connection to the instance");
        expect(point().cssClass).toContain("poph-rail__cluster-point--alert");

        stateHealth.current = { health: null, disconnected: false, degraded: false };
        expect(point().title).toBe("POP Harness Cluster · checking the instance");
        expect(point().cssClass).toContain("poph-rail__cluster-point--neutral");

        stateHealth.current = { health: { version: "0.9.1" }, disconnected: false, degraded: false };
    });

    it("outside the organization screens, with no organization open, says Select organization", () => {
        prepareSession("global", TWO_ORGS);
        buildRail("/");

        expect(screen.getByRole("combobox")).toHaveTextContent("Select organization");
    });

    it("with no organization at all, the trigger says No organization and the popover explains", async () => {
        const user = userEvent.setup();
        prepareSession("global", []);
        buildRail("/orgs/org_1/structure");

        const selector = screen.getByRole("combobox");
        expect(selector).toHaveTextContent("No organization");

        await user.click(selector);

        expect(screen.queryByRole("option")).toBeNull();
        expect(screen.getByRole("status")).toHaveTextContent("No organization");
    });

    it("with an org token, the trigger shows its own organization and does not open the list", async () => {
        const user = userEvent.setup();
        prepareSession("org", [{ id: "org_1", name: "Old Market", slug: "old-market" }]);
        buildRail("/orgs/org_1/structure");

        const selector = screen.getByRole("combobox");
        expect(selector).toBeDisabled();
        expect(selector).toHaveTextContent("Old Market");

        await user.click(selector);
        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("choosing another organization with no pending changes navigates to it", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        await user.click(screen.getByRole("option", { name: /New Clinic/ }));

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_2");
        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("the first combobox item is Manage Organizations and goes to the list", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        const administrar = screen.getByRole("option", { name: /Manage Organizations/ });
        expect(screen.getAllByRole("option")[0]).toBe(administrar);

        await user.click(administrar);

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs");
        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("Manage Organizations with pending changes asks for confirmation before leaving", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { dirty: true });

        await user.click(screen.getByRole("combobox"));
        await user.click(screen.getByRole("option", { name: /Manage Organizations/ }));

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1/structure");
    });

    it("choosing the organization already open does not navigate", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        await user.click(screen.getByRole("option", { name: /Old Market/ }));

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1/structure");
        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("choosing another organization with pending changes asks for confirmation before leaving", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure", { dirty: true });

        await user.click(screen.getByRole("combobox"));
        await user.click(screen.getByRole("option", { name: /New Clinic/ }));

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1/structure");
    });

    it("on open, the focus goes to the search field", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));

        expect(screen.getByRole("textbox", { name: /Filter organizations/ })).toHaveFocus();
    });

    it("Esc closes without navigating and returns the focus to the trigger", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        await user.keyboard("{Escape}");

        expect(screen.queryByRole("listbox")).toBeNull();
        expect(screen.getByRole("combobox")).toHaveFocus();
        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1/structure");
    });

    it("clicking outside closes the selector without returning the focus", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        expect(screen.getByRole("listbox")).toBeInTheDocument();

        await user.click(screen.getByTestId("path"));

        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("typing filters by name or slug, ignoring accent and case", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        await user.type(screen.getByRole("textbox", { name: /Filter organizations/ }), "CLINIC");

        expect(screen.getByRole("option", { name: /New Clinic/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /Old Market/ })).toBeNull();
        expect(screen.queryByRole("option", { name: /Manage Organizations/ })).toBeNull();

        await user.clear(screen.getByRole("textbox", { name: /Filter organizations/ }));
        await user.type(screen.getByRole("textbox", { name: /Filter organizations/ }), "old-market");
        expect(screen.getByRole("option", { name: /Old Market/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /New Clinic/ })).toBeNull();
    });

    it("a search with no result shows the message with the term", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        await user.type(screen.getByRole("textbox", { name: /Filter organizations/ }), "xyz");

        expect(screen.queryByRole("option")).toBeNull();
        expect(screen.getByRole("status")).toHaveTextContent("No organization found for “xyz”");
    });

    it("arrows and Enter walk the list and open the chosen organization, returning the focus", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        const field = screen.getByRole("textbox", { name: /Filter organizations/ });
        const administrar = screen.getByRole("option", { name: /Manage Organizations/ });
        const clinica = screen.getByRole("option", { name: /New Clinic/ });

        expect(field).toHaveAttribute("aria-activedescendant", administrar.id);
        await user.keyboard("{ArrowDown}{ArrowDown}");
        expect(field).toHaveAttribute("aria-activedescendant", clinica.id);
        expect(clinica).toHaveAttribute("aria-selected", "true");

        await user.keyboard("{Enter}");

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_2");
        expect(screen.getByRole("combobox")).toHaveFocus();
    });

    it("End and Home go to the last and the first option, and the down arrow does not go past the end", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));
        const field = screen.getByRole("textbox", { name: /Filter organizations/ });
        const administrar = screen.getByRole("option", { name: /Manage Organizations/ });
        const clinica = screen.getByRole("option", { name: /New Clinic/ });

        await user.keyboard("{End}");
        expect(field).toHaveAttribute("aria-activedescendant", clinica.id);
        await user.keyboard("{ArrowDown}");
        expect(field).toHaveAttribute("aria-activedescendant", clinica.id);
        await user.keyboard("{Home}");
        expect(field).toHaveAttribute("aria-activedescendant", administrar.id);
    });

    it("each organization status stays in the accessible name of the option", async () => {
        const user = userEvent.setup();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs/org_1/structure");

        await user.click(screen.getByRole("combobox"));

        expect(screen.getByRole("option", { name: /Old Market/ })).toHaveAccessibleName(/Active/);
        expect(screen.getByRole("option", { name: /New Clinic/ })).toHaveAccessibleName(/Inactive/);
    });

    it("the footer shows the instance version and the shortcuts button opens the list", async () => {
        const user = userEvent.setup();
        const onOpenShortcuts = vi.fn();
        prepareSession("global", TWO_ORGS);
        buildRail("/orgs", { onOpenShortcuts });

        expect(screen.getByText("POP Harness v0.9.1 · Rust")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Atalhos" })).toBeNull();

        await user.click(screen.getByRole("button", { name: "? shortcuts" }));
        expect(onOpenShortcuts).toHaveBeenCalledTimes(1);
    });

    describe("CF-02: rail de 240 px e modo foco de 64 px", () => {
        function buildState(
            compact: boolean,
            onToggleCompact = vi.fn(),
            path = "/orgs",
        ) {
            prepareSession("global", TWO_ORGS);
            return {
                onToggleCompact,
                ...render(
                    <MemoryRouter initialEntries={[path]}>
                        <SessionProvider>
                            <GuardChangesProvider>
                                <Rail
                                    onOpenShortcuts={() => {}}
                                    compact={compact}
                                    onToggleCompact={onToggleCompact}
                                />
                            </GuardChangesProvider>
                        </SessionProvider>
                    </MemoryRouter>,
                ),
            };
        }

        it("expanded: shows the cluster chip in the list and the collapse button", async () => {
            const user = userEvent.setup();
            const { onToggleCompact } = buildState(false);

            expect(screen.getByText("POP Harness Cluster")).toBeInTheDocument();
            expect(screen.getByText("POP Harness v0.9.1 · Rust")).toBeInTheDocument();
            expect(screen.queryByRole("button", { name: "Expand sidebar" })).toBeNull();

            await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
            expect(onToggleCompact).toHaveBeenCalledTimes(1);
        });

        it("in focus: the cluster chip becomes a 32×32 tile with the name in the title", () => {
            buildState(true);

            const chip = screen.getByText("POP Harness Cluster").closest(".poph-rail__cluster");
            expect(chip).toHaveClass("poph-rail__cluster--compact");
            expect(chip).toHaveAttribute("title", "POP Harness Cluster · instance responding");
            expect(screen.queryByText("POP Harness v0.9.1 · Rust")).toBeNull();
            expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeInTheDocument();
            expect(screen.getByRole("link", { name: /Organizations/ })).toHaveAttribute(
                "title",
                "Organizations",
            );
        });

        it("in focus: with an organization open, the selector becomes a tile and the popover opens beside it", async () => {
            const user = userEvent.setup();
            buildState(true, vi.fn(), "/orgs/org_1/structure");

            expect(screen.queryByText("POP Harness Cluster")).toBeNull();
            const selector = screen.getByRole("combobox");
            expect(selector).toHaveAttribute("title", "Old Market");
            expect(selector.closest(".poph-org-select")).toHaveClass("poph-org-select--compact");

            await user.click(selector);
            expect(screen.getByRole("listbox")).toBeInTheDocument();
        });

        it("the toggle button stays reachable by keyboard in both states", async () => {
            const user = userEvent.setup();
            const { onToggleCompact } = buildState(true);

            const expandir = screen.getByRole("button", { name: "Expand sidebar" });
            expandir.focus();
            expect(expandir).toHaveFocus();
            await user.keyboard("{Enter}");
            expect(onToggleCompact).toHaveBeenCalledTimes(1);
        });
    });
});

describe("CF-07: assistant selector at the top of the rail", () => {
    function agent(partial: Partial<Agent> & Pick<Agent, "id" | "name" | "slug">): Agent {
        return {
            org_id: "org_1",
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
            ...partial,
        };
    }

    const MATRIX = agent({
        id: "agt_1",
        name: "Matrix Attendant",
        slug: "atendente-matrix",
        model: "gemini-3.8-flash",
        status: "active",
    });
    const PATINHAS = agent({
        id: "agt_2",
        name: "Patinhas",
        slug: "patinhas",
        status: "inactive",
    });
    const TRIAGEM = agent({
        id: "agt_3",
        name: "Triagem",
        slug: "triagem",
        model: "gpt-6-sol",
        status: "active",
    });
    const OUTSIDE_LIST = agent({
        id: "agt_9",
        name: "Archived Assistant",
        slug: "agente-arquivado",
        status: "archived",
    });

    function prepareServer(
        options: {
            agents?: Agent[];
            standalone?: { agent: Agent } | { failure: true };
            failureList?: boolean;
        } = {},
    ) {
        const server = new FakeServer();
        const standalone = options.standalone;
        if (standalone && "agent" in standalone) {
            server.respond("GET", `/agents/${standalone.agent.id}`, {
                status: 200,
                body: standalone.agent,
            });
        } else if (standalone) {
            server.respond("GET", "/agents/", () =>
                apiError(404, "not_found", "assistant not found"),
            );
        }
        server.respond("GET", "/agents", () =>
            options.failureList
                ? apiError(500, "internal", "could not read the assistants")
                : {
                      status: 200,
                      body: { items: options.agents ?? [MATRIX, PATINHAS, TRIAGEM], next_cursor: null },
                  },
        );
        server.install();
        return server;
    }

    function build(path: string, compact = false) {
        prepareSession("global", TWO_ORGS);
        return render(
            <MemoryRouter initialEntries={[path]}>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Rail onOpenShortcuts={() => {}} compact={compact} />
                        <Probe />
                    </GuardChangesProvider>
                </SessionProvider>
            </MemoryRouter>,
        );
    }

    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("shows the link back to the organization assistants", () => {
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        expect(screen.getByRole("link", { name: "Org Assistants" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents",
        );
    });

    it("instead of the organization selector, shows the assistant from the URL with model and status", async () => {
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" });
        expect(trigger).toHaveTextContent("Matrix Attendant");
        expect(trigger).toHaveTextContent("gemini-3.8-flash · Active");
        expect(screen.queryByText("POP Harness Cluster")).toBeNull();
        expect(screen.queryByRole("combobox", { name: /^Organization:/ })).toBeNull();
    });

    it("an assistant with no model of its own shows the server default and the status", async () => {
        prepareServer();
        build("/orgs/org_1/agents/agt_2/files");

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Patinhas" });
        expect(trigger).toHaveTextContent("server default model · Inactive");
    });

    it("opens the organization assistant list with search by name", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));

        const field = screen.getByRole("textbox", { name: /Filter assistants/ });
        expect(field).toHaveFocus();
        expect(screen.getAllByRole("option")).toHaveLength(3);

        await user.type(field, "TRIAGE");
        expect(screen.getByRole("option", { name: /Triage/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /Patinhas/ })).toBeNull();

        await user.clear(field);
        await user.type(field, "patinhas");
        expect(screen.getByRole("option", { name: /Patinhas/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /Triage/ })).toBeNull();
    });

    it("marks the open assistant with the check and does not navigate when choosing it", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));
        const current = screen.getByRole("option", { name: /Matrix Attendant/ });
        expect(current).toHaveAttribute("aria-current", "true");

        await user.click(current);

        expect(screen.queryByRole("listbox")).toBeNull();
        expect(screen.getByTestId("path")).toHaveTextContent(
            "/orgs/org_1/agents/agt_1/instructions",
        );
    });

    it("switching assistant with pending changes asks for confirmation before leaving", async () => {
        const user = userEvent.setup();
        prepareServer();
        prepareSession("global", TWO_ORGS);
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/agents/agt_1/instructions"]}>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Rail onOpenShortcuts={() => {}} />
                        <Dirty />
                        <Probe />
                    </GuardChangesProvider>
                </SessionProvider>
            </MemoryRouter>,
        );

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));
        await user.click(screen.getByRole("option", { name: /Triage/ }));

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent(
            "/orgs/org_1/agents/agt_1/instructions",
        );
    });

    it("arrows and Enter switch assistant, going to its Instructions", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));
        const field = screen.getByRole("textbox", { name: /Filter assistants/ });
        const triagem = screen.getByRole("option", { name: /Triage/ });

        expect(field).toHaveAttribute("aria-activedescendant", screen.getByRole("option", { name: /Matrix Attendant/ }).id);
        await user.keyboard("{ArrowDown}{ArrowDown}");
        expect(field).toHaveAttribute("aria-activedescendant", triagem.id);

        await user.keyboard("{Enter}");

        expect(screen.getByTestId("path")).toHaveTextContent("/orgs/org_1/agents/agt_3/instructions");
        expect(screen.getByRole("combobox")).toHaveFocus();
    });

    it("Esc closes without navigating and returns the focus to the trigger", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));
        await user.keyboard("{Escape}");

        expect(screen.queryByRole("listbox")).toBeNull();
        expect(screen.getByRole("combobox")).toHaveFocus();
        expect(screen.getByTestId("path")).toHaveTextContent(
            "/orgs/org_1/agents/agt_1/instructions",
        );
    });

    it("clicking outside closes the selector", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }));
        expect(screen.getByRole("listbox")).toBeInTheDocument();

        await user.click(screen.getByTestId("path"));

        expect(screen.queryByRole("listbox")).toBeNull();
    });

    it("an organization with no assistants shows the empty state in the popover", async () => {
        const user = userEvent.setup();
        prepareServer({ agents: [] });
        build("/orgs/org_1/agents/agt_1/instructions");

        await user.click(await screen.findByRole("combobox"));
        expect(screen.getByRole("status")).toHaveTextContent("No assistant in this organization");
    });

    it("an assistant read failure appears in the popover and does not take the navigation down", async () => {
        const user = userEvent.setup();
        prepareServer({ failureList: true });
        build("/orgs/org_1/agents/agt_1/instructions");

        const trigger = await screen.findByRole("combobox");
        expect(trigger).toHaveAccessibleName("Assistant: Assistants unavailable");
        await user.click(trigger);
        expect(await screen.findByRole("status")).toHaveTextContent(
            "Could not read the assistants",
        );
        expect(screen.getByRole("link", { name: "Test Chat" })).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Org Assistants" })).toBeInTheDocument();
    });

    it("an assistant from the URL outside the list is read alone and shows its name", async () => {
        prepareServer({ standalone: { agent: OUTSIDE_LIST } });
        build("/orgs/org_1/agents/agt_9/instructions");

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Archived Assistant" });
        expect(trigger).toHaveTextContent("Archived Assistant");
        expect(trigger).toHaveTextContent("Archived");
    });

    it("an assistant from the URL that no longer exists appears as not found, without breaking the screen", async () => {
        prepareServer({ standalone: { failure: true } });
        build("/orgs/org_1/agents/agt_9/instructions");

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Assistant not found" });
        expect(trigger).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Org Assistants" })).toBeInTheDocument();
    });

    it("one request per organization: opening the list twice does not re-read the assistants", async () => {
        const user = userEvent.setup();
        const server = prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions");

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" });
        await user.click(trigger);
        await user.keyboard("{Escape}");
        await user.click(trigger);

        expect(server.callsFor("GET", "/agents")).toHaveLength(1);
    });

    it("in focus mode, the link and the trigger become tiles and the popover opens beside them", async () => {
        const user = userEvent.setup();
        prepareServer();
        build("/orgs/org_1/agents/agt_1/instructions", true);

        const trigger = await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" });
        expect(trigger).toHaveAttribute("title", "Matrix Attendant");
        expect(trigger.closest(".poph-agent-select")).toHaveClass("poph-agent-select--compact");

        const goBack = screen.getByRole("link", { name: "Org Assistants" });
        expect(goBack).toHaveClass("poph-agent-select__return--compact");

        await user.click(trigger);
        expect(screen.getByRole("listbox")).toBeInTheDocument();
    });

    it("with an organization token, the assistant selector keeps working", async () => {
        prepareSession("org", [{ id: "org_1", name: "Old Market", slug: "old-market" }]);
        prepareServer();
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/agents/agt_1/instructions"]}>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Rail onOpenShortcuts={() => {}} />
                        <Probe />
                    </GuardChangesProvider>
                </SessionProvider>
            </MemoryRouter>,
        );

        expect(
            await screen.findByRole("combobox", { name: "Assistant: Matrix Attendant" }),
        ).toBeEnabled();
    });

    it("outside the assistant routes, the top stays the organization selector", () => {
        prepareServer();
        build("/orgs/org_1/structure");

        expect(screen.getByRole("combobox", { name: "Organization: Old Market" })).toBeInTheDocument();
        expect(screen.queryByRole("link", { name: "Org Assistants" })).toBeNull();
    });
});

describe("CF-09: assistant cockpit in the rail", () => {
    const AGENT: Agent = {
        id: "agt_1",
        org_id: "org_1",
        name: "Matrix Attendant",
        slug: "atendente-matrix",
        description: "",
        status: "active",
        model: "gemini-3.8-flash",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
    };

    function prepareServer() {
        const server = new FakeServer();
        server.respond("GET", "/agents", {
            status: 200,
            body: { items: [AGENT], next_cursor: null },
        });
        server.install();
        return server;
    }

    function build(path: string, options: { compact?: boolean; dirty?: boolean } = {}) {
        prepareSession("global", TWO_ORGS);
        return render(
            <MemoryRouter initialEntries={[path]}>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Rail onOpenShortcuts={() => {}} compact={options.compact ?? false} />
                        {options.dirty && <Dirty />}
                        <Probe />
                    </GuardChangesProvider>
                </SessionProvider>
            </MemoryRouter>,
        );
    }

    const ROUTE = "/orgs/org_1/agents/agt_1/instructions";

    it("on the assistant routes, the rail has the board 03 items in the drawing order", () => {
        prepareServer();
        build(ROUTE);

        const labels = [
            "Instructions & Prompts",
            "Knowledge Base",
            "Assistant Files",
            "Routing & Skills",
            "Model & Parameters (Jev)",
            "Test Chat",
            "Turn Inspection",
        ];
        const list = screen.getByRole("navigation").querySelector(".sofa-sidebar-rail__list");
        const order = Array.from(list?.querySelectorAll(".sofa-rail-item__label") ?? []).map(
            (no) => no.textContent,
        );
        expect(order).toEqual(labels);
        expect(screen.getByText("Diagnostics & Testing")).toBeInTheDocument();
        expect(screen.queryByText("TENANTS AND RESOURCES")).toBeNull();
        expect(screen.queryByText("SYSTEM")).toBeNull();
    });

    it("each active item goes to the real assistant screen", () => {
        prepareServer();
        build(ROUTE);

        const routes: [string, string][] = [
            ["Instructions & Prompts", "instructions"],
            ["Knowledge Base", "knowledge-base"],
            ["Assistant Files", "files"],
            ["Routing & Skills", "routing"],
            ["Model & Parameters (Jev)", "model-jev"],
            ["Test Chat", "test-chat"],
        ];
        for (const [label, tab] of routes) {
            expect(screen.getByRole("link", { name: label })).toHaveAttribute(
                "href",
                `/orgs/org_1/agents/agt_1/${tab}`,
            );
        }
    });

    it("the current route item is highlighted, and only it", () => {
        prepareServer();
        build("/orgs/org_1/agents/agt_1/routing");

        expect(screen.getByRole("link", { name: "Routing & Skills" })).toHaveAttribute(
            "aria-current",
            "page",
        );
        expect(screen.getByRole("link", { name: "Instructions & Prompts" })).not.toHaveAttribute(
            "aria-current",
        );
    });

    it("at the assistant root, Instructions & Prompts already appears active", () => {
        prepareServer();
        build("/orgs/org_1/agents/agt_1");

        const link = screen.getByRole("link", { name: "Instructions & Prompts" });
        expect(link.querySelector(".sofa-rail-item")).toHaveAttribute("aria-current", "true");
    });

    it("every cockpit route exists in App.tsx", () => {
        const declared = Array.from(AppSource.matchAll(/path="([^"]+)"/g), (finding) => finding[1] ?? "");
        const agentParent = "/orgs/:orgId/agents/:agentId";
        const nested = AppSource.includes(`path="${agentParent}"`);
        for (const entry of ITEMS_COCKPIT_AGENT) {
            const route = entry.route({ orgId: "org_1", agentId: "agt_1", totalOrgs: null });
            if (route === null) continue;
            const fallback = route
                .replace("/orgs/org_1", "/orgs/:orgId")
                .replace("/agents/agt_1", "/agents/:agentId");
            const child = fallback.startsWith(`${agentParent}/`)
                ? fallback.slice(agentParent.length + 1)
                : "";
            expect(declared.includes(fallback) || (nested && declared.includes(child))).toBe(true);
        }
    });

    it("Turn Inspection stays 'coming soon', disabled and not navigating", async () => {
        const user = userEvent.setup();
        prepareServer();
        build(ROUTE);

        expect(screen.queryByRole("link", { name: "Turn Inspection" })).toBeNull();
        const button = screen.getByRole("button", { name: /Turn Inspection/ });
        expect(button).toBeDisabled();
        expect(button).toHaveTextContent("coming soon");

        await user.click(button);
        expect(screen.getByTestId("path")).toHaveTextContent(ROUTE);
    });

    it("the footer shows 'Assistant: <name>' instead of the version", async () => {
        prepareServer();
        build(ROUTE);

        expect(await screen.findByText("Assistant: Matrix Attendant")).toBeInTheDocument();
        expect(screen.queryByText("POP Harness v0.9.1 · Rust")).toBeNull();
    });

    it("in focus mode the items become tiles with title and the section title leaves the scene", () => {
        prepareServer();
        build(ROUTE, { compact: true });

        expect(screen.queryByText("Diagnostics & Testing")).toBeNull();
        expect(screen.queryByText(/^Assistant: /)).toBeNull();
        expect(screen.getByRole("link", { name: "Instructions & Prompts" })).toHaveAttribute(
            "title",
            "Instructions & Prompts",
        );
        const soonItem = screen.getByRole("button", { name: /Turn Inspection/ });
        expect(soonItem.closest(".poph-rail__blocked")).toHaveAttribute(
            "title",
            "Turn Inspection",
        );
    });

    it("switching screen from the cockpit with pending changes asks for confirmation", async () => {
        const user = userEvent.setup();
        prepareServer();
        build(ROUTE, { dirty: true });

        await user.click(screen.getByRole("link", { name: "Assistant Files" }));

        expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
        expect(screen.getByTestId("path")).toHaveTextContent(ROUTE);
    });

    it("outside the assistant routes, the rail keeps the usual groups and items", () => {
        prepareServer();
        build("/orgs/org_1/structure");

        expect(screen.getByText("TENANTS AND RESOURCES")).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Assistants" })).toBeInTheDocument();
        expect(screen.queryByText("Instructions & Prompts")).toBeNull();
        expect(screen.queryByText("Diagnostics & Testing")).toBeNull();
    });
});
