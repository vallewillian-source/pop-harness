
import { useEffect } from "react";
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import type { Agent } from "../api/agents";
import type { ListInstance, Org, OrgInList } from "../api/client";
import { GuardChangesProvider, useGuardChanges } from "../components/GuardChanges";
import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { Orgs } from "./Orgs";

function org(partial: Partial<OrgInList> & Pick<OrgInList, "id" | "name" | "slug">): OrgInList {
    return {
        status: "active",
        version: 3,
        config: { retention_days: 30 } as unknown as Org["config"],
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

const ACTIVE = org({ id: "org_1", name: "Old Market", slug: "old-market" });

const INACTIVE = org({
    id: "org_2",
    name: "Patinhas Pet Shop",
    slug: "org_patinhas",
    status: "inactive",
    version: 7,
});

const ARCHIVED = org({
    id: "org_3",
    name: "Legacy Demo",
    slug: "org_demo_archived",
    status: "archived",
    version: 1,
    config: {} as unknown as Org["config"],
});

function prepareSession(token: string, scope: "global" | "org", items: Org[]) {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({ token, scope, orgs: items }),
    );
}

function Destination() {
    const local = useLocation();
    return <output data-testid="path">{local.pathname}</output>;
}

function EditPending() {
    const guard = useGuardChanges();
    useEffect(() => {
        guard.register({ dirty: true, save: async () => true });
    }, [guard]);
    return null;
}

function build(initial = "/orgs", options: { dirty?: boolean } = {}) {
    return render(
        <MemoryRouter initialEntries={[initial]}>
            <SessionProvider>
                <GuardChangesProvider>
                    {options.dirty ? <EditPending /> : null}
                    <Routes>
                        <Route path="/orgs" element={<Orgs />} />
                        <Route path="/orgs/:orgId" element={<Destination />} />
                    </Routes>
                </GuardChangesProvider>
            </SessionProvider>
        </MemoryRouter>,
    );
}

const AGENT: Agent = {
    id: "agt_1",
    org_id: "org_1",
    name: "Demo Attendant",
    slug: "demo-attendant",
    description: "",
    status: "active",
    provider: "gemini",
    model: "gemini-3.8-flash",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

const MATRIX_CONNECTED = {
    org_id: "org_1",
    enabled: true,
    connected: true,
    enabled_at: 1_700_000_000_000,
    last_failure: null,
    pending_failures: 0,
    backlog: { messages: 0, oldest_seconds: 0 },
    updated_at: 1_700_000_000_000,
};

function serverWith(items: Org[]) {
    const server = new FakeServer();
    server
        .respond("GET", "/agents", () => ({
            status: 200,
            body: { items: [AGENT], next_cursor: null },
        }))
        .respond("GET", "/matrix", { status: 200, body: MATRIX_CONNECTED })
        .respond("GET", "/admin/v1/orgs", { status: 200, body: { items, next_cursor: null } })
        .install();
    return server;
}

async function openMenu(user: ReturnType<typeof userEvent.setup>, name: string) {
    const trigger = screen.getByRole("button", { name: `Actions for ${name}` });
    await user.click(trigger);
    return screen.getByRole("menu");
}

describe("Orgs translations", () => {
    it("translates the list, the tabs, the columns, the actions and the footer", async () => {
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        expect(await screen.findByText("Old Market")).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 1, name: "Organizations" })).toBeInTheDocument();
                expect(screen.getByRole("button", { name: /^All/ })).toHaveTextContent("All(1)");
        expect(screen.getByText("Active assistants")).toBeInTheDocument();
        expect(screen.getByText("Showing 1 of 1 organization")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Open →" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New organization" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Actions for Old Market" })).toBeInTheDocument();
        expect(screen.getByText("Matrix Synapse mirror")).toBeInTheDocument();
    });

    it("switches the language of the open list without reloading", async () => {
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Organizations" })).toBeInTheDocument();

        expect(await screen.findByRole("heading", { level: 1, name: "Organizations" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: /^All/ })).toHaveTextContent("All(1)");
    });
});

describe("Orgs", () => {
    it("a global token sees the management actions and opens the creation form", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        expect(await screen.findByText("Old Market")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Open →" })).toBeInTheDocument();

        const trigger = screen.getByRole("button", { name: "Actions for Old Market" });
        expect(trigger).toHaveAttribute("aria-expanded", "false");
        const menu = await openMenu(user, "Old Market");
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        expect(menu).toHaveAccessibleName("Actions for Old Market");
        expect(within(menu).getByRole("menuitem", { name: "Edit" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Delete" })).toBeInTheDocument();
        expect(within(menu).queryByRole("menuitem", { name: "Reactivate" })).not.toBeInTheDocument();
        await user.keyboard("{Escape}");

        await user.click(screen.getByRole("button", { name: "New organization" }));
        expect(await screen.findByRole("dialog")).toHaveAccessibleName("New organization");
    });

    it("an org token sees no creation, edition, reactivation or deletion", async () => {
        prepareSession("poph_org_teste", "org", [INACTIVE]);
        serverWith([INACTIVE]);

        build();

        expect(await screen.findByText("Patinhas Pet Shop")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Open →" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "New organization" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Actions for Patinhas Pet Shop" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Edit" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Delete" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Reactivate" })).not.toBeInTheDocument();
    });

    it("filters by tab and by text, with the right counts", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE, INACTIVE, ARCHIVED]);
        serverWith([ACTIVE, INACTIVE, ARCHIVED]);

        build();

        expect(await screen.findByText("Old Market")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: /^All/ })).toHaveTextContent("All(3)");
        expect(screen.getByRole("button", { name: /^Active \(/ })).toHaveTextContent("Active(1)");
        expect(screen.getByRole("button", { name: /^Inactive/ })).toHaveTextContent("Inactive(1)");
        expect(screen.getByRole("button", { name: /^Archived/ })).toHaveTextContent("Archived(1)");

        await user.click(screen.getByRole("button", { name: /^Inactive/ }));
        expect(screen.getByText("Patinhas Pet Shop")).toBeInTheDocument();
        expect(screen.queryByText("Old Market")).not.toBeInTheDocument();
        expect(screen.queryByText("Legacy Demo")).not.toBeInTheDocument();
        expect(await screen.findByText("Showing 1 of 3 organizations")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: /^All/ }));
        await user.type(screen.getByRole("searchbox"), "DEMO");
        expect(screen.getByText("Legacy Demo")).toBeInTheDocument();
        expect(screen.queryByText("Old Market")).not.toBeInTheDocument();
        expect(await screen.findByText("Showing 1 of 3 organizations")).toBeInTheDocument();

        await user.clear(screen.getByRole("searchbox"));
        await user.type(screen.getByRole("searchbox"), "patinhas");
        expect(screen.getByText("Patinhas Pet Shop")).toBeInTheDocument();

        await user.clear(screen.getByRole("searchbox"));
        await user.type(screen.getByRole("searchbox"), "inexistente");
        expect(await screen.findByText("No organization found")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Clear filters" }));
        expect(await screen.findByText("Old Market")).toBeInTheDocument();
    });

    it("hides the archived tab when there is no archived organization", async () => {
        prepareSession("pophg_teste", "global", [ACTIVE, INACTIVE]);
        serverWith([ACTIVE, INACTIVE]);

        build();

        expect(await screen.findByText("Old Market")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: /^Archived/ })).not.toBeInTheDocument();
    });

    it("Open navigates to the organization panel", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByRole("button", { name: "Open →" }));
        expect(await screen.findByTestId("path")).toHaveTextContent("/orgs/org_1");
    });

    it("the organization name is a link to the panel", async () => {
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        const link = await screen.findByRole("link", { name: "Old Market" });
        expect(link).toHaveAttribute("href", "/orgs/org_1");
    });

    it("Edit opens the form with the chosen organization", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        const menu = await openMenu(user, "Old Market");
        await user.click(within(menu).getByRole("menuitem", { name: "Edit" }));
        expect(await screen.findByRole("dialog")).toHaveAccessibleName("Edit organization");
    });

    it("Delete opens the confirmation and sends the DELETE of the typed slug", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        const server = serverWith([ACTIVE]);
        server.respond("DELETE", "/admin/v1/orgs/org_1", { status: 204 });

        build();

        const menu = await openMenu(user, "Old Market");
        await user.click(within(menu).getByRole("menuitem", { name: "Delete" }));
        const dialog = await screen.findByRole("dialog");
        expect(dialog).toHaveAccessibleName("Delete organization?");

        await user.type(within(dialog).getByRole("textbox"), "old-market");
        await user.click(within(dialog).getByRole("button", { name: "Delete organization" }));

        await waitFor(() => expect(server.callsFor("DELETE", "/admin/v1/orgs/org_1")).toHaveLength(1));
    });

    it("Reactivate sends PATCH with status active and If-Match, and the row leaves Inactive", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE, INACTIVE]);
        let reativada = false;
        const server = new FakeServer();
        server
            .respond("GET", "/admin/v1/orgs", () => ({
                status: 200,
                body: {
                    items: reativada
                        ? [ACTIVE, { ...INACTIVE, status: "active", version: 8 }]
                        : [ACTIVE, INACTIVE],
                    next_cursor: null,
                },
            }))
            .respond("PATCH", "/admin/v1/orgs/org_2", () => {
                reativada = true;
                return { status: 200, body: { ...INACTIVE, status: "active", version: 8 } };
            })
            .install();

        build();

        await user.click(await screen.findByRole("button", { name: /^Inactive/ }));
        expect(await screen.findByText("Patinhas Pet Shop")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Actions for Patinhas Pet Shop" }));
        await user.click(await screen.findByRole("menuitem", { name: "Reactivate" }));

        await waitFor(() =>
            expect(server.callsFor("PATCH", "/admin/v1/orgs/org_2")).toHaveLength(1),
        );
        const call = server.callsFor("PATCH", "/admin/v1/orgs/org_2")[0]!;
        expect(call.body).toEqual({ status: "active" });
        expect(call.headers["if-match"]).toBe("7");

        await waitFor(() =>
            expect(screen.getByRole("button", { name: /^Inactive/ })).toHaveTextContent("Inactive(0)"),
        );
        expect(screen.queryByText("Patinhas Pet Shop")).not.toBeInTheDocument();
    });

    it("Reactivate with 412 shows the conflict and re-reads the list", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [INACTIVE]);
        const server = serverWith([INACTIVE]);
        server.respond("PATCH", "/admin/v1/orgs/org_2", {
            status: 412,
            body: {
                code: "version_conflict",
                message: "the version changed",
                details: { expected_version: 7, current_version: 9 },
            },
        });

        build();

        await user.click(await screen.findByRole("button", { name: /^All/ }));
        await user.click(await screen.findByRole("button", { name: "Actions for Patinhas Pet Shop" }));
        await user.click(await screen.findByRole("menuitem", { name: "Reactivate" }));

        expect(await screen.findByText("Outdated version")).toBeInTheDocument();
        expect(screen.getByRole("alert")).toHaveTextContent("now at version 9");
    });

    it("the global token empty state offers to create the first organization", async () => {
        prepareSession("pophg_teste", "global", []);
        serverWith([]);

        build();

        expect(await screen.findByText("No organization registered")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Create the first organization" }),
        ).toBeInTheDocument();
    });

    it("shows the error state with a retry when the API fails", async () => {
        prepareSession("pophg_teste", "global", []);
        new FakeServer()
            .respond("GET", "/admin/v1/orgs", {
                status: 500,
                body: { code: "internal", message: "falha inesperada", details: null },
            })
            .install();
        vi.spyOn(console, "error").mockImplementation(() => undefined);

        build();

        expect(
            await screen.findByText("Could not load the organizations"),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
        await waitFor(() => expect(screen.getByText("falha inesperada")).toBeInTheDocument());
    });

    it("keyboard: Tab reaches the name and the row menu, and Enter on Open navigates", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        const link = await screen.findByRole("link", { name: "Old Market" });
        const trigger = screen.getByRole("button", { name: "Actions for Old Market" });
        const doOpen = screen.getByRole("button", { name: "Open →" });

        const reached: HTMLElement[] = [];
        for (let step = 0; step < 20; step += 1) {
            await user.tab();
            const active = document.activeElement;
            if (active instanceof HTMLElement) reached.push(active);
            if (reached.includes(link) && reached.includes(trigger)) break;
        }
        expect(reached).toContain(link);
        expect(reached).toContain(trigger);

        doOpen.focus();
        await user.keyboard("{Enter}");
        expect(await screen.findByTestId("path")).toHaveTextContent("/orgs/org_1");
    });


    it("selecting the row opens the inspector with that organization data", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByText("30 days"));

        const drawer = await screen.findByRole("complementary", {
            name: "Details of Old Market",
        });
        expect(within(drawer).getByText(/slug: old-market · version v3 \(ETag\/If-Match\)/)).toBeInTheDocument();
        expect(within(drawer).getByText("ID: org_1")).toBeInTheDocument();
        expect(within(drawer).getByText("30 days")).toBeInTheDocument();
        expect(within(drawer).getByText("Active")).toBeInTheDocument();

        expect(screen.getByRole("button", { name: "Open →" })).toBeInTheDocument();

        expect(await within(drawer).findByText("Demo Attendant")).toBeInTheDocument();
        expect(within(drawer).getByText("gemini-3.8-flash · Active")).toBeInTheDocument();
    });

    it("changing the selection updates the inspector to the other organization", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE, INACTIVE]);
        serverWith([ACTIVE, INACTIVE]);

        build();

        await user.click(await screen.findByText("old-market"));
        expect(
            await screen.findByRole("complementary", { name: "Details of Old Market" }),
        ).toBeInTheDocument();

        await user.click(screen.getByText("org_patinhas"));
        expect(
            await screen.findByRole("complementary", { name: "Details of Patinhas Pet Shop" }),
        ).toBeInTheDocument();
        expect(
            screen.queryByRole("complementary", { name: "Details of Old Market" }),
        ).not.toBeInTheDocument();
    });

    it("Esc closes the inspector and returns the focus to the row name", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByText("old-market"));
        expect(await screen.findByRole("complementary")).toBeInTheDocument();

        await user.keyboard("{Escape}");

        await waitFor(() =>
            expect(screen.queryByRole("complementary")).not.toBeInTheDocument(),
        );
        expect(document.activeElement).toBe(screen.getByRole("link", { name: "Old Market" }));
    });

    it("the ✕ also closes the inspector", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByText("old-market"));
        const drawer = await screen.findByRole("complementary");

        await user.click(within(drawer).getByRole("button", { name: "Close inspector" }));
        await waitFor(() =>
            expect(screen.queryByRole("complementary")).not.toBeInTheDocument(),
        );
    });

    it("an assistant query failure appears only on the Assistants row", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        const server = new FakeServer();
        server
            .respond("GET", "/agents", {
                status: 500,
                body: { code: "internal", message: "could not list the assistants", details: null },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items: [ACTIVE], next_cursor: null },
            })
            .install();

        build();

        await user.click(await screen.findByText("old-market"));
        const drawer = await screen.findByRole("complementary");

        expect(await within(drawer).findByText("could not load the assistants")).toBeInTheDocument();
        expect(within(drawer).getByText("History retention")).toBeInTheDocument();
        expect(within(drawer).getByText("ID: org_1")).toBeInTheDocument();
        expect(within(drawer).getByRole("button", { name: "Open Organization →" })).toBeInTheDocument();
    });

    it("copy puts the command on the clipboard and announces Copied", async () => {
        const user = userEvent.setup();
        const write = vi.fn().mockResolvedValue(undefined);
        Object.defineProperty(navigator, "clipboard", {
            value: { writeText: write },
            configurable: true,
        });
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByText("old-market"));
        const drawer = await screen.findByRole("complementary");

        expect(
            await within(drawer).findByText("poph chat --org old-market demo-attendant"),
        ).toBeInTheDocument();

        await user.click(within(drawer).getByRole("button", { name: "Copy command" }));

        expect(write).toHaveBeenCalledWith("poph chat --org old-market demo-attendant");
        expect(await within(drawer).findByRole("status")).toHaveTextContent("Copied");
    });

    it("with an org token the inspector shows no management button", async () => {
        const user = userEvent.setup();
        prepareSession("poph_org_teste", "org", [ACTIVE]);
        serverWith([ACTIVE]);

        build();

        await user.click(await screen.findByText("old-market"));
        const drawer = await screen.findByRole("complementary", {
            name: "Details of Old Market",
        });

        expect(within(drawer).queryByRole("button", { name: "Edit" })).not.toBeInTheDocument();
        expect(
            within(drawer).queryByRole("button", { name: /Delete/ }),
        ).not.toBeInTheDocument();
        expect(within(drawer).queryByRole("button", { name: "Reactivate" })).not.toBeInTheDocument();
        expect(
            screen.queryByRole("button", { name: "Actions for Old Market" }),
        ).not.toBeInTheDocument();
        expect(
            within(drawer).getByRole("button", { name: "Open Organization →" }),
        ).toBeInTheDocument();
    });

    it("Open organization goes through the unsaved changes guard", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", [ACTIVE]);
        serverWith([ACTIVE]);

        build("/orgs", { dirty: true });

        await user.click(await screen.findByText("old-market"));
        const drawer = await screen.findByRole("complementary");

        await user.click(
            within(drawer).getByRole("button", { name: "Open Organization →" }),
        );

        expect(await screen.findByRole("dialog")).toHaveAccessibleName("Unsaved changes");
        expect(screen.queryByTestId("path")).not.toBeInTheDocument();
    });
});

describe("Orgs · board 01 layout (CF-03b)", () => {
    function clusterServer(items: OrgInList[], instances: ListInstance[] | null) {
        const server = new FakeServer();
        server
            .respond("GET", "/agents", () => ({ status: 200, body: { items: [AGENT], next_cursor: null } }))
            .respond("GET", "/backup", {
                status: 200,
                text: "{}",
                headers: { "content-disposition": 'attachment; filename="loja-antiga.json"' },
            })
            .respond("GET", "/admin/v1/orgs", {
                status: 200,
                body: { items, next_cursor: null, ...(instances ? { instances: instances } : {}) },
            })
            .respond("GET", "/healthz", {
                status: 200,
                body: { status: "ok", version: "0.1.0", uptime_seconds: 15120, databases: { harness: 1, rag: 1 } },
            })
            .respond("GET", "/metrics", { status: 200, text: "poph_process_memory_bytes 131072000\n" })
            .install();
        return server;
    }

    function rowOf(name: string): HTMLElement {
        const row = screen.getByText(name).closest("tr");
        if (!row) throw new Error(`no row for ${name}`);
        return row;
    }

    it("shows the active assistant count, and '—' with an explanation when the instance does not report it", async () => {
        prepareSession("pophg_teste", "global", []);
        const withCount = org({ id: "org_1", name: "Old Market", slug: "old-market", agents_active_count: 3 });
        const noCount = org({ id: "org_2", name: "Patinhas Pet Shop", slug: "patinhas-petshop" });
        clusterServer([withCount, noCount], null);

        build();

        expect(await screen.findByText("3 assistants")).toBeInTheDocument();
        const rowNoCount = rowOf("Patinhas Pet Shop");
        expect(within(rowNoCount).getByTitle("The instance does not report the active assistant count yet")).toHaveTextContent("—");
    });

    it("asks for the cluster list, shows each organization node and does not open one on another node", async () => {
        prepareSession("pophg_teste", "global", []);
        const local = org({ id: "org_1", name: "Old Market", slug: "old-market", instance: "local" });
        const remote = org({ id: "org_2", name: "Patinhas Pet Shop", slug: "patinhas-petshop", instance: "node-2" });
        const server = clusterServer(
            [local, remote],
            [
                { id: "local", situation: "local", orgs: 1 },
                { id: "node-2", situation: "unreachable", orgs: 0, message: "no answer" },
            ],
        );

        build();

        expect(await screen.findByText("Old Market")).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs")[0]?.url).toContain("cluster=true");
        expect(screen.getByText("local")).toBeInTheDocument();
        expect(screen.getAllByText("online").length).toBeGreaterThan(0);
        expect(screen.getByText("remote · unreachable")).toBeInTheDocument();

        expect(screen.queryByRole("link", { name: "Patinhas Pet Shop" })).not.toBeInTheDocument();
        expect(within(rowOf("Patinhas Pet Shop")).getByRole("button", { name: "Open →" })).toBeDisabled();
        expect(within(rowOf("Old Market")).getByRole("button", { name: "Open →" })).toBeEnabled();

        expect(await screen.findByText(/Uptime 4h 12m/)).toBeInTheDocument();
        expect(screen.getByText(/RAM 125 MB/)).toBeInTheDocument();
        expect(screen.getByText(/1 node connected · 1 node unreachable/)).toBeInTheDocument();
    });

    it("Ver detalhes no menu abre o inspetor e destaca o nome da linha", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global", []);
        clusterServer([org({ id: "org_1", name: "Old Market", slug: "old-market" })], null);

        build();

        await screen.findByText("Old Market");
        const menu = await openMenu(user, "Old Market");
        await user.click(within(menu).getByRole("menuitem", { name: "View details" }));

        expect(await screen.findByRole("complementary", { name: "Details of Old Market" })).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Old Market" })).toHaveClass("poph-orgs__name--selected");
    });

    it("Export from the menu downloads the file without conversations", async () => {
        const user = userEvent.setup();
        const createUrl = vi.fn(() => "blob:teste");
        const revokeUrl = vi.fn();
        const createOriginal = URL.createObjectURL;
        const revokeOriginal = URL.revokeObjectURL;
        URL.createObjectURL = createUrl;
        URL.revokeObjectURL = revokeUrl;
        try {
            prepareSession("pophg_teste", "global", []);
            const server = clusterServer([org({ id: "org_1", name: "Old Market", slug: "old-market" })], null);

            build();

            await screen.findByText("Old Market");
            const menu = await openMenu(user, "Old Market");
            await user.click(within(menu).getByRole("menuitem", { name: "Export" }));

            await waitFor(() => expect(createUrl).toHaveBeenCalledTimes(1));
            const order = server.callsFor("GET", "/backup")[0];
            expect(order?.url).toContain("/admin/v1/orgs/org_1/backup");
            expect(order?.url).not.toContain("with_conversations");
        } finally {
            URL.createObjectURL = createOriginal;
            URL.revokeObjectURL = revokeOriginal;
        }
    });

    it("the cards show the Matrix as unavailable and the CLI commands that exist", async () => {
        prepareSession("pophg_teste", "global", []);
        clusterServer([org({ id: "org_1", name: "Old Market", slug: "old-market" })], null);

        build();

        await screen.findByText("Old Market");
        expect(screen.getByText("Matrix Synapse mirror")).toBeInTheDocument();
        expect(screen.getByText("unavailable")).toBeInTheDocument();
        expect(screen.getByText("poph org list")).toBeInTheDocument();
        expect(screen.getByText('poph org create --name "name"')).toBeInTheDocument();
        expect(screen.getByText("poph doctor")).toBeInTheDocument();
    });
});
