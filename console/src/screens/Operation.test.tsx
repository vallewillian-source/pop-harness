
import { describe, expect, it, vi, type Mock } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { FakeServer, apiError } from "../testing/server";
import {
    Operation,
    formatMemory,
    formatUptime,
    formatDatabaseVersion,
    REFRESH_INTERVAL_MS,
    messageFailure,
} from "./Operation";
import { ApiError } from "../api/client";
import { waitForModalFocus } from "../testing/modal";

const HEALTH_OK = {
    status: "ok",
    version: "0.9.1",
    uptime_seconds: 90_000,
    databases: { harness: 12, rag: 3 },
};

const METRICS = [
    "# HELP poph_turn_queue Turnos esperando na fila.",
    "poph_turn_queue 4",
    "poph_output_queue 0",
    "poph_conversations_active 2",
    "poph_agents_loaded 1",
    "poph_process_memory_bytes 67108864",
    "poph_harness_db_bytes 2097152",
    "poph_rag_db_bytes 1048576",
    "poph_calls_llm_total 15",
    "poph_errors_llm_total 1",
    "poph_calls_jev_total 9",
    "poph_errors_jev_total 0",
    "poph_calls_evolution_total 0",
    "poph_errors_evolution_total 0",
    "poph_tokens_total 4800",
    "",
].join("\n");

const LIST_TWO_PLUGINS = {
    items: [
        { kind: "eco", situation: "ok", name: "Plugin Eco", version: "0.1.0" },
        {
            kind: "quebrado",
            situation: "unavailable",
            message:
                "the plugin of this kind did not answer the handshake; check the program declared in `[plugins].integrations`",
        },
    ],
};

const MANIFEST_ECHO = {
    name: "Plugin Eco",
    kind: "eco",
    version: "0.1.0",
    configuration: { type: "object", properties: { sender: {}, mode: {} } },
    secrets: { type: "object", properties: { token: {} } },
};

function build(path = "/orgs/org_1/operacao") {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/operacao" element={<Operation />} />
            </Routes>
        </MemoryRouter>,
    );
}

function section(title: string): HTMLElement {
    const header = screen.getByRole("heading", { level: 2, name: title });
    const block = header.closest("section");
    if (!block) throw new Error(`section with no block: ${title}`);
    return block;
}

function serverDefault(
    health: { status: number; body?: unknown } = { status: 200, body: HEALTH_OK },
    list: { status: number; body?: unknown } = { status: 200, body: { items: [] } },
) {
    return new FakeServer()
        .respond("GET", "/healthz", health)
        .respond("GET", "/metrics", { status: 200, text: METRICS })
        .respond("GET", "/manifests", list)
        .install();
}

describe("formatting", () => {
    it("uptime in operator language", () => {
        expect(formatUptime(30)).toBe("less than 1 min");
        expect(formatUptime(300)).toBe("5 min");
        expect(formatUptime(3_725)).toBe("1 h and 2 min");
        expect(formatUptime(90_000)).toBe("1 day and 1 h");
        expect(formatUptime(2 * 86_400 + 7_200)).toBe("2 days and 2 h");
    });

    it("memory in KB, MB or GB with the locale separator", () => {
        expect(formatMemory(512 * 1024)).toBe("512 KB");
        expect(formatMemory(1_572_864)).toBe("1.5 MB");
        expect(formatMemory(2 * 1024 ** 3)).toBe("2 GB");
    });

    it("database version zero means it could not be read", () => {
        expect(formatDatabaseVersion(0)).toBe("no version stored yet");
        expect(formatDatabaseVersion(12)).toBe("schema 12");
    });

    it("error messages, without the raw body", () => {
        expect(messageFailure(new ApiError(403, "x", "cru"), "the plugin")).toMatch(/does not reach this organization/);
        expect(messageFailure(new ApiError(404, "x", "cru"), "the plugin")).toBe("Could not find the plugin.");
        expect(messageFailure(new ApiError(500, "x", "cru"), "the plugin")).toMatch(/error \(500\)/);
        expect(messageFailure(new ApiError(0, "rede", "cru"), "the plugin")).toMatch(/Could not reach the instance/);
    });
});

describe("Operation: health and metrics", () => {
    it("shows the server up, the uptime, the queues and the resources", async () => {
        serverDefault();

        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Instance health" })).toBeInTheDocument();
        const server = await waitFor(() => {
            const block = section("Server");
            expect(within(block).getByText("Up, with the databases responding")).toBeInTheDocument();
            return block;
        });
        expect(within(server).getByText("0.9.1")).toBeInTheDocument();
        expect(within(server).getByText("1 day and 1 h")).toBeInTheDocument();
        expect(within(server).getByText("schema 12")).toBeInTheDocument();

        const queues = section("Queues and resources");
        expect(within(queues).getByText("Turns waiting in the queue")).toBeInTheDocument();
        expect(within(queues).getByText("4")).toBeInTheDocument();
        expect(within(queues).getByText("64 MB")).toBeInTheDocument();
        expect(within(queues).getByText("15 · with errors: 1")).toBeInTheDocument();
        expect(within(queues).getByText("4,800")).toBeInTheDocument();
    });

    it("a 503 health with a body appears as up, with one database not answering", async () => {
        serverDefault({ status: 503, body: { ...HEALTH_OK, status: "degraded" } });

        build();

        expect(await screen.findByText("Up, but one of the databases did not respond")).toBeInTheDocument();
        expect(within(section("Server")).getByText("0.9.1")).toBeInTheDocument();
    });

    it("a server error shows 'Try again' and does not take the metrics down", async () => {
        serverDefault({ status: 500, body: { code: "internal", message: "failure" } });

        build();

        const block = await waitFor(() => {
            const b = section("Server");
            expect(within(b).getByText("Could not read the server state")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(within(section("Queues and resources")).getByText("Turns waiting in the queue")).toBeInTheDocument();
    });

    it("'Try again' repeats the request of the section with an error", async () => {
        const server = new FakeServer()
            .respond("GET", "/healthz", apiError(500, "internal", "failure"))
            .respond("GET", "/metrics", { status: 200, text: METRICS })
            .respond("GET", "/manifests", { status: 200, body: { items: [] } })
            .install();
        build();

        const block = await waitFor(() => {
            const b = section("Server");
            expect(within(b).getByRole("button", { name: "Try again" })).toBeInTheDocument();
            return b;
        });
        const before = server.callsFor("GET", "/healthz").length;
        await userEvent.click(within(block).getByRole("button", { name: "Try again" }));

        await waitFor(() => expect(server.callsFor("GET", "/healthz").length).toBeGreaterThan(before));
    });

    it("metrics with no known value show 'not reported', with no invented zero", async () => {
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", { status: 200, text: "# only a comment\n" })
            .respond("GET", "/manifests", { status: 200, body: { items: [] } })
            .install();

        build();

        const queues = await waitFor(() => {
            const b = section("Queues and resources");
            expect(within(b).getAllByText("not reported").length).toBeGreaterThan(0);
            return b;
        });
        expect(within(queues).queryByText("0")).toBeNull();
    });

    it("a metrics error shows 'Try again' and goes on with the health", async () => {
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", apiError(500, "internal", "failure"))
            .respond("GET", "/manifests", { status: 200, body: { items: [] } })
            .install();

        build();

        const queues = await waitFor(() => {
            const b = section("Queues and resources");
            expect(within(b).getByText("Could not read the metrics")).toBeInTheDocument();
            return b;
        });
        expect(within(queues).getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(within(section("Server")).getByText("Up, with the databases responding")).toBeInTheDocument();
    });

    it("the Refresh button repeats the requests", async () => {
        const server = serverDefault();
        build();
        await screen.findByText("Up, with the databases responding");
        const before = server.callsFor("GET", "/healthz").length;

        await userEvent.click(screen.getByRole("button", { name: "Refresh" }));

        await waitFor(() => expect(server.callsFor("GET", "/healthz").length).toBeGreaterThan(before));
        expect(server.callsFor("GET", "/metrics").length).toBeGreaterThanOrEqual(2);
        expect(server.callsFor("GET", "/manifests").length).toBeGreaterThanOrEqual(2);
    });

    it("updates alone every 15 s, and not when the tab is hidden", async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true });
        try {
            expect(REFRESH_INTERVAL_MS).toBe(15_000);
            const server = serverDefault();
            build();
            await screen.findByText("Up, with the databases responding");
            const start = server.callsFor("GET", "/healthz").length;

            let visible = "hidden";
            Object.defineProperty(document, "visibilityState", {
                configurable: true,
                get: () => visible,
            });
            await act(async () => {
                await vi.advanceTimersByTimeAsync(REFRESH_INTERVAL_MS);
            });
            expect(server.callsFor("GET", "/healthz").length).toBe(start);

            visible = "visible";
            await act(async () => {
                await vi.advanceTimersByTimeAsync(REFRESH_INTERVAL_MS);
            });
            expect(server.callsFor("GET", "/healthz").length).toBeGreaterThan(start);
        } finally {
            delete (document as unknown as Record<string, unknown>).visibilityState;
            vi.useRealTimers();
        }
    });
});

describe("Operation: list of declared plugins (HR-48c)", () => {
    it("shows the list: the plugin up with a detail button, and the unavailable one flagged without a button", async () => {
        serverDefault(undefined, { status: 200, body: LIST_TWO_PLUGINS });
        build();

        const list = await screen.findByRole("list", { name: "Declared plugins" });
        const items = within(list).getAllByRole("listitem");
        expect(items).toHaveLength(2);

        const eco = items[0] as HTMLElement;
        expect(within(eco).getByText("Plugin Eco")).toBeInTheDocument();
        expect(within(eco).getByText("Up")).toBeInTheDocument();
        expect(within(eco).getByText(/version 0\.1\.0/)).toBeInTheDocument();
        expect(within(eco).getByRole("button", { name: "See details of plugin eco" })).toBeInTheDocument();

        const quebrado = items[1] as HTMLElement;
        expect(within(quebrado).getByText("Unavailable")).toBeInTheDocument();
        expect(within(quebrado).getByText(/did not answer the handshake/)).toBeInTheDocument();
        expect(quebrado.textContent).toContain("[plugins].integrations");
        expect(quebrado.textContent).not.toContain("`");
        expect(within(quebrado).queryByRole("button")).toBeNull();
    });

    it("an empty list shows the explanation of how to declare, without treating it as an error", async () => {
        serverDefault(undefined, { status: 200, body: { items: [] } });
        build();

        expect(
            await screen.findByText(/No plugin declared in this instance/),
        ).toBeInTheDocument();
        expect(screen.getByText("[plugins].integrations")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
    });

    it("while the list loads, warns that the first request can take a while", async () => {
        serverDefault(undefined, { status: 200, body: LIST_TWO_PLUGINS });
        build();

        expect(screen.getByText(/Checking plugins/)).toBeInTheDocument();
        await screen.findByRole("list", { name: "Declared plugins" });
        expect(screen.queryByText(/Checking plugins/)).toBeNull();
    });

    it("erro 403 na lista explica o token e 'Try again' recupera a lista", async () => {
        let calls = 0;
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", { status: 200, text: METRICS })
            .respond("GET", "/manifests", () => {
                calls += 1;
                return calls === 1
                    ? apiError(403, "forbidden", "another org")
                    : { status: 200, body: LIST_TWO_PLUGINS };
            })
            .install();
        build();

        const block = await waitFor(() => {
            const b = section("Declared plugins");
            expect(within(b).getByText("Could not read the plugin list")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText(/does not reach this organization/)).toBeInTheDocument();

        await userEvent.click(within(block).getByRole("button", { name: "Try again" }));

        expect(await screen.findByRole("button", { name: "See details of plugin eco" })).toBeInTheDocument();
        expect(screen.queryByText("Could not read the plugin list")).toBeNull();
    });

    it("a list error takes neither the health nor the metrics down", async () => {
        serverDefault(undefined, apiError(500, "internal", "failure"));
        build();

        await screen.findByText("Up, with the databases responding");
        expect(within(section("Queues and resources")).getByText("Turns waiting in the queue")).toBeInTheDocument();
        expect(within(section("Declared plugins")).getByText("Could not read the plugin list")).toBeInTheDocument();
    });

    it("the detail opens from the list row and shows name, version and the field count", async () => {
        const server = new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", { status: 200, text: METRICS })
            .respond("GET", "/admin/v1/orgs/org_1/manifests/eco", { status: 200, body: MANIFEST_ECHO })
            .respond("GET", "/manifests", { status: 200, body: LIST_TWO_PLUGINS })
            .install();
        build();

        await userEvent.click(await screen.findByRole("button", { name: "See details of plugin eco" }));

        const detail = await waitFor(() => {
            const block = document.querySelector('dl[aria-label="Details of plugin eco"]');
            expect(block).not.toBeNull();
            return block as HTMLElement;
        });
        expect(within(detail).getByText("Plugin Eco")).toBeInTheDocument();
        expect(within(detail).getByText("0.1.0")).toBeInTheDocument();
        expect(within(detail).getByText("2")).toBeInTheDocument();
        expect(within(detail).getByText("1")).toBeInTheDocument();
        expect(server.callsFor("GET", "/manifests/eco")).toHaveLength(1);
        expect(
            screen.getByRole("button", { name: "See details of plugin eco" }),
        ).toHaveAttribute("aria-pressed", "true");
    });

    it("a plugin that does not answer in the detail (503) explains and offers 'Try again'", async () => {
        new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", { status: 200, text: METRICS })
            .respond("GET", "/admin/v1/orgs/org_1/manifests/eco", apiError(503, "manifest_unavailable", "no answer"))
            .respond("GET", "/manifests", { status: 200, body: LIST_TWO_PLUGINS })
            .install();
        build();

        await userEvent.click(await screen.findByRole("button", { name: "See details of plugin eco" }));

        expect(
            await screen.findByText("The plugin is declared, but it did not answer the connection test."),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    });
});

describe("Operation: export and import the organization (HR-48e-2)", () => {
    it("the operation screen shows the section, and the automatic refresh downloads and sends nothing", async () => {
        const server = serverDefault(undefined, { status: 200, body: { items: [] } });
        build();

        expect(await screen.findByRole("heading", { level: 2, name: "Export and import the organization" })).toBeInTheDocument();
        await screen.findByText("Up, with the databases responding");
        expect(server.callsFor("GET", "/backup")).toHaveLength(0);
        expect(server.callsFor("POST", "/backup/import")).toHaveLength(0);
    });
});

describe("Operation: cluster, map reload (HR-48f)", () => {
    const MAP_UNIQUE = {
        mode: "instancia_unica",
        instance_id: "",
        default_instance: null,
        secret_configured: false,
        instances: [],
        orgs: {},
    };
    const MAP_TWO = {
        mode: "cluster",
        instance_id: "a",
        default_instance: "a",
        secret_configured: true,
        instances: [
            { id: "a", url: "http://a.internal:8080", local: true },
            { id: "b", url: "http://b.internal:8080", local: false },
        ],
        orgs: { org_1: "b", org_2: "b" },
    };
    const REPORT_WITH_CHANGE = {
        changed: true,
        fingerprint_before: "1111aaaa2222bbbb3333",
        fingerprint_after: "9999cccc8888dddd7777",
        before: MAP_UNIQUE,
        after: MAP_TWO,
        orgs_that_swapped: [
            { org: "org_2", from: null, to: "b" },
            { org: "org_1", from: "a", to: "b" },
        ],
        instances_added: ["b"],
        instances_removed: ["c"],
    };
    const REPORT_NO_CHANGE = {
        changed: false,
        fingerprint_before: "5555",
        fingerprint_after: "5555",
        before: MAP_TWO,
        after: MAP_TWO,
        orgs_that_swapped: [],
        instances_added: [],
        instances_removed: [],
    };
    const REPORT_SINGLE_INSTANCE = {
        changed: false,
        fingerprint_before: "0000",
        fingerprint_after: "0000",
        before: MAP_UNIQUE,
        after: MAP_UNIQUE,
        orgs_that_swapped: [],
        instances_added: [],
        instances_removed: [],
    };

    function serverWithReload(response: Parameters<FakeServer["respond"]>[2]) {
        return new FakeServer()
            .respond("GET", "/healthz", { status: 200, body: HEALTH_OK })
            .respond("GET", "/metrics", { status: 200, text: METRICS })
            .respond("GET", "/manifests", { status: 200, body: { items: [] } })
            .respond("POST", "/admin/v1/cluster/reload", response)
            .install();
    }

    async function openConfirmation(): Promise<HTMLElement> {
        await userEvent.click(within(section("Cluster")).getByRole("button", { name: "Reload cluster map" }));
        const dialog = await screen.findByRole("dialog");
        await waitForModalFocus();
        return dialog;
    }

    async function confirmReload() {
        const dialog = await openConfirmation();
        await userEvent.click(within(dialog).getByRole("button", { name: "Reload now" }));
    }

    it("the section appears, and the button only opens the confirmation: nothing is sent before confirming", async () => {
        const server = serverWithReload({ status: 200, body: REPORT_NO_CHANGE });
        build();
        await screen.findByText("Up, with the databases responding");

        const dialog = await openConfirmation();

        expect(within(dialog).getByText(/re-reads this installation's cluster file/i)).toBeInTheDocument();
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(0);
    });

    it("canceling the confirmation sends nothing", async () => {
        const server = serverWithReload({ status: 200, body: REPORT_NO_CHANGE });
        build();
        await screen.findByText("Up, with the databases responding");
        const dialog = await openConfirmation();

        await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(0);
        expect(screen.getByText(/No reload made in this session yet/)).toBeInTheDocument();
    });

    it("200 with a change: shows what changed, the full fingerprint in the title and the orgs that swapped", async () => {
        const server = serverWithReload({ status: 200, body: REPORT_WITH_CHANGE });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("Map reloaded: there were changes")).toBeInTheDocument();
            return b;
        });
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(1);
        expect(within(block).getByText("1111aaaa2222…")).toHaveAttribute("title", "1111aaaa2222bbbb3333");
        expect(within(block).getByText("9999cccc8888…")).toHaveAttribute("title", "9999cccc8888dddd7777");
        const table = within(block).getByRole("table", { name: "Map before and after the reload" });
        expect(within(table).getByRole("rowheader", { name: "Mode" }).closest("tr")).toHaveTextContent("Single instanceCluster");
        const orgs = within(block).getByRole("list", { name: "Orgs that changed instance" });
        expect(within(orgs).getByText("org_2: from no destination to b")).toBeInTheDocument();
        expect(within(orgs).getByText("org_1: from a to b")).toBeInTheDocument();
        expect(within(block).getByText(/Instances removed:/).textContent).toContain("c");
    });

    it("with no secret on screen: only 'configured' or 'not configured' appears", async () => {
        serverWithReload({ status: 200, body: REPORT_WITH_CHANGE });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        await waitFor(() => expect(within(section("Cluster")).getByText("configured")).toBeInTheDocument());
        expect(document.body.textContent).not.toMatch(/segredo_configurado/);
        expect(document.body.textContent).not.toMatch(/internal:8080/);
    });

    it("200 with no change: says nothing changed and the content was already in use", async () => {
        serverWithReload({ status: 200, body: REPORT_NO_CHANGE });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("Map reloaded: nothing changed")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText("The file has the same content as the map that was already in use.")).toBeInTheDocument();
        expect(within(block).getByText("No org changed instance.")).toBeInTheDocument();
    });

    it("single instance mode appears as a normal situation, not as an error", async () => {
        serverWithReload({ status: 200, body: REPORT_SINGLE_INSTANCE });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText(/runs in single instance mode/)).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText(/This is not an error/)).toBeInTheDocument();
        expect(within(block).queryByRole("alert")).toBeNull();
    });

    it("400 invalid_cluster: lists the problems, says the previous map stays, and shows the file", async () => {
        serverWithReload(
            apiError(400, "invalid_cluster", "invalid cluster.toml: instance 'b' has no address", {
                file: "/etc/poph/cluster.toml",
                problems: ["instance 'b' has no address", "'org_9' points to an instance that does not exist"],
            }),
        );
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("The cluster file has errors")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText(/Nothing changed: the instance keeps the map that was already in use/)).toBeInTheDocument();
        expect(within(block).getByText("File: /etc/poph/cluster.toml")).toBeInTheDocument();
        const list = within(block).getByRole("list", { name: "Problems found in the cluster file" });
        expect(within(list).getAllByRole("listitem")).toHaveLength(2);
        expect(within(list).getByText("'org_9' points to an instance that does not exist")).toBeInTheDocument();
    });

    it("400 after a reload that worked: keeps the last result, marked as previous", async () => {
        let calls = 0;
        serverWithReload(() => {
            calls += 1;
            return calls === 1
                ? { status: 200, body: REPORT_WITH_CHANGE }
                : apiError(400, "invalid_cluster", "invalid cluster.toml", { file: "/x/cluster.toml", problems: ["line 3: error"] });
        });
        build();
        await screen.findByText("Up, with the databases responding");
        await confirmReload();
        await waitFor(() => expect(within(section("Cluster")).getByText("Reload result")).toBeInTheDocument());

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("The cluster file has errors")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText("Last successful reload in this session")).toBeInTheDocument();
        expect(within(block).getByText("Map reloaded: there were changes")).toBeInTheDocument();
    });

    it("403: says the action requires a global token, instead of a generic error", async () => {
        serverWithReload(apiError(403, "forbidden", "an org token cannot do this action"));
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("This action requires a global token")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText(/an organization token does not reach this action/)).toBeInTheDocument();
    });

    it("while the reload runs, the button stays locked and a second click sends no other request", async () => {
        const server = serverWithReload({ status: 200, body: REPORT_NO_CHANGE });
        const fetchFake = fetch as unknown as Mock;
        const original = fetchFake.getMockImplementation();
        if (!original) throw new Error("fake fetch with no implementation");
        let release: () => void = () => undefined;
        const hold = new Promise<void>((resolver) => {
            release = resolver;
        });
        fetchFake.mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
            if ((init?.method ?? "GET").toUpperCase() === "POST") await hold;
            return original(input, init);
        });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const button = await waitFor(() => {
            const b = within(section("Cluster")).getByRole("button", { name: /Reload cluster map/ });
            expect(b).toBeDisabled();
            return b;
        });
        await userEvent.click(button);
        expect(within(section("Cluster")).getByText("Reloading the map…")).toBeInTheDocument();
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(0);

        release();

        await waitFor(() => expect(within(section("Cluster")).getByText("Map reloaded: nothing changed")).toBeInTheDocument());
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(1);
        expect(within(section("Cluster")).getByRole("button", { name: /Reload cluster map/ })).toBeEnabled();
    });

    it("a network failure does not break the screen: warns it does not know whether it was applied and offers 'Try again'", async () => {
        const server = serverWithReload({ status: 200, body: REPORT_NO_CHANGE });
        const fetchFake = fetch as unknown as Mock;
        const original = fetchFake.getMockImplementation();
        if (!original) throw new Error("fake fetch with no implementation");
        fetchFake.mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
            if ((init?.method ?? "GET").toUpperCase() === "POST") throw new TypeError("Failed to fetch");
            return original(input, init);
        });
        build();
        await screen.findByText("Up, with the databases responding");

        await confirmReload();

        const block = await waitFor(() => {
            const b = section("Cluster");
            expect(within(b).getByText("Could not reload the map")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText(/do not know whether the reload was applied/)).toBeInTheDocument();
        expect(within(section("Server")).getByText("Up, with the databases responding")).toBeInTheDocument();

        await userEvent.click(within(block).getByRole("button", { name: "Try again" }));
        expect(await screen.findByRole("dialog")).toBeInTheDocument();
        expect(server.callsFor("POST", "/admin/v1/cluster/reload")).toHaveLength(0);
    });
});
