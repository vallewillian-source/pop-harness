
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { FakeServer, apiError, type Call } from "../testing/server";
import { ApiError, setToken, whenExpired } from "../api/client";
import { setLocale, translate } from "../i18n";
import { waitForModalFocus } from "../testing/modal";
import {
    Matrix,
    conflictMessage,
    messageSpace,
    buildRows,
    statusConnection,
    textOrigin,
    valueFailures,
    valueLag,
} from "./Matrix";

const ORG = "org_1";
const PATH = `/admin/v1/orgs/${ORG}/matrix`;

const MODULE_OFF = {
    org_id: ORG,
    enabled: false,
    enabled_at: null,
    updated_at: 1700,
    connected: true,
    backlog: { messages: 0, oldest_seconds: 0 },
    pending_failures: 0,
    last_failure: null,
};

const MODULE_ON = {
    org_id: ORG,
    enabled: true,
    enabled_at: 1_700_000_000_000,
    updated_at: 2400,
    connected: true,
    backlog: { messages: 3, oldest_seconds: 65 },
    pending_failures: 1,
    last_failure: "WhatsApp refused the send",
};

const DEPARTMENTS = {
    items: [
        { id: "dep_1", org_id: ORG, name: "Sales", status: "active", version: 1, updated_at: 1 },
        { id: "dep_2", org_id: ORG, name: "Support", status: "active", version: 1, updated_at: 1 },
        { id: "dep_3", org_id: ORG, name: "Legacy", status: "archived", version: 1, updated_at: 1 },
    ],
    next_cursor: null,
};

const SPACE_SUPPORT = {
    alias: "#dep_dep2:matrix-dev.local",
    created_at: 1,
    department_id: "dep_2",
    department_name: "Support",
    origin: "auto",
    space_room_id: "!suporte:matrix-dev.local",
    updated_at: 1,
};

function build(path = `/orgs/${ORG}/matrix`) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/matrix" element={<Matrix />} />
            </Routes>
        </MemoryRouter>,
    );
}

function serverDefault(
    options: {
        module?: unknown;
        moduleStatus?: number;
        spaces?: unknown[];
        spacesStatus?: number;
        departments?: unknown;
    } = {},
) {
    return new FakeServer()
        .respond("GET", `${PATH}/spaces`, {
            status: options.spacesStatus ?? 200,
            body: options.spacesStatus === 500
                ? { code: "interno", message: "failure" }
                : { items: options.spaces ?? [] },
        })
        .respond("PUT", `${PATH}/spaces`, {
            status: 200,
            body: { ...SPACE_SUPPORT, department_id: "dep_1", space_room_id: "!novo:matrix-dev.local" },
        })
        .respond("DELETE", `${PATH}/spaces/`, {
            status: 200,
            body: { department_id: "dep_2", removed: true, rooms_forgotten: 1 },
        })
        .respond("GET", "/departments", {
            status: 200,
            body: options.departments ?? DEPARTMENTS,
        })
        .respond("GET", PATH, {
            status: options.moduleStatus ?? 200,
            body: options.moduleStatus && options.moduleStatus !== 200
                ? { code: "interno", message: "failure" }
                : options.module ?? MODULE_OFF,
        })
        .respond("PUT", PATH, (call) => ({
            status: 200,
            body: { ...MODULE_ON, enabled: (call.body as { enabled: boolean }).enabled },
        }))
        .install();
}

function first(calls: Call[]): Call {
    const [firstCall] = calls;
    if (!firstCall) throw new Error("the expected call did not happen");
    return firstCall;
}

function rowFrom(name: string): HTMLElement {
    const table = screen.getByRole("table", { name: "Spaces by department" });
    const row = within(table)
        .getAllByRole("row")
        .find((cell) => within(cell).queryByText(name, { exact: true }) !== null);
    if (!row) throw new Error(`no row for ${name}`);
    return row;
}

async function dialogOpened(): Promise<HTMLElement> {
    return waitFor(() => {
        const d = document.querySelector('[role="dialog"]');
        if (!d) throw new Error("no dialog");
        return d as HTMLElement;
    });
}

function section(title: string): HTMLElement {
    const header = screen.getByRole("heading", { level: 2, name: title });
    const block = header.closest("section");
    if (!block) throw new Error(`section with no block: ${title}`);
    return block;
}

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    setToken(null);
    whenExpired(null);
});

describe("screen texts", () => {
    it("connection: connected, disconnected and unknown when it comes as null", () => {
        expect(statusConnection(true)).toEqual({ value: "Connected" });
        expect(statusConnection(false).value).toBe("Disconnected");
        expect(statusConnection(null).value).toBe("Unknown");
        expect(statusConnection(undefined).value).toBe("Unknown");
    });

    it("backlog and failures in the panel abbreviation", () => {
        expect(valueLag(0)).toBe("0 msgs behind");
        expect(valueLag(1)).toBe("1 msg behind");
        expect(valueLag(142)).toBe("142 msgs behind");
        expect(valueFailures(0)).toBe("0 pending");
        expect(valueFailures(1)).toBe("1 pending");
        expect(textOrigin("auto")).toBe("Automatic (module)");
        expect(textOrigin("linked")).toBe("Linked (Element)");
    });

    it("409 and 400 errors show the API instruction; the rest goes through the common translation", () => {
        expect(messageSpace(new ApiError(409, "x", "invite the bot and give it power 50"), "the space")).toBe(
            "invite the bot and give it power 50",
        );
        expect(messageSpace(new ApiError(404, "x", "cru"), "the department")).toBe(
            "Could not find the department.",
        );
    });

    it("rows: every active department appears; an archived department space does not vanish", () => {
        const activeList = DEPARTMENTS.items as Parameters<typeof buildRows>[0];
        const rows = buildRows(activeList, [SPACE_SUPPORT]);
        expect(rows.map((row) => [row.name, row.space !== null])).toEqual([
            ["Sales", false],
            ["Support", true],
        ]);
        const orphan = buildRows(activeList, [{ ...SPACE_SUPPORT, department_id: "dep_3", department_name: "Legacy" }]);
        expect(orphan.find((row) => row.name === "Legacy")?.archived).toBe(true);
    });
});

describe("module in this organization", () => {
    it("indicator strip: enabled, cut, Synapse, backlog, failures and last failure, with no conversation data", async () => {
        serverDefault({ module: MODULE_ON });

        build();

        const block = await waitFor(() => {
            const b = section("Module in this organization");
            expect(within(b).getByText("Enabled")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText("Connected")).toBeInTheDocument();
        expect(within(block).getByText("3 msgs behind")).toBeInTheDocument();
        expect(within(block).getByText("the oldest one for 1 min")).toBeInTheDocument();
        expect(within(block).getByText("1 pending")).toBeInTheDocument();
        expect(within(block).getByText("WhatsApp refused the send")).toBeInTheDocument();
        expect(within(block).getByText(/active · since/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disable module" })).toBeInTheDocument();
    });

    it("a null connection appears as unknown and a module never enabled says so", async () => {
        serverDefault({ module: { ...MODULE_OFF, connected: null } });

        build();

        const block = await waitFor(() => {
            const b = section("Module in this organization");
            expect(within(b).getByText("Unknown")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText("not configured in this instance")).toBeInTheDocument();
        expect(within(block).getByText("paused · never enabled")).toBeInTheDocument();
        expect(within(block).getByText("—")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Enable Matrix module" })).toBeInTheDocument();
    });

    it("module disabled: says that enabling does not bring the earlier history", async () => {
        serverDefault({ module: MODULE_OFF });

        build();

        expect(await screen.findByText("Matrix module disabled for this organization")).toBeInTheDocument();
        expect(screen.getByText(/earlier history is not brought over/)).toBeInTheDocument();
    });

    it("Synapse down with the module on: warns that mirroring stopped and offers 'Try reconnecting'", async () => {
        const server = serverDefault({ module: { ...MODULE_ON, connected: false } });

        build();

        expect(
            await screen.findByText(/sending to Element is piling up in the queue/),
        ).toBeInTheDocument();
        expect(screen.getByText(/keep working normally, with no message loss/)).toBeInTheDocument();
        const before = server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length;
        await userEvent.click(screen.getByRole("button", { name: "Try reconnecting" }));
        await waitFor(() =>
            expect(
                server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length,
            ).toBeGreaterThan(before),
        );
    });

    it("loading: shows the skeleton before the answer arrives", async () => {
        vi.stubGlobal("fetch", vi.fn(() => new Promise(() => {})));

        build();

        const block = section("Module in this organization");
        expect(block.querySelector(".sofa-skeleton")).not.toBeNull();
        expect(within(block).queryByText("Enabled")).toBeNull();
        expect(within(block).queryByText("Disabled")).toBeNull();
    });

    it("a read error shows 'Try again' and repeats the request", async () => {
        const server = serverDefault({ moduleStatus: 500 });

        build();

        const block = await waitFor(() => {
            const b = section("Module in this organization");
            expect(within(b).getByText("Could not read the module state")).toBeInTheDocument();
            return b;
        });
        const before = server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length;
        await userEvent.click(within(block).getByRole("button", { name: "Try again" }));

        await waitFor(() =>
            expect(
                server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length,
            ).toBeGreaterThan(before),
        );
    });

    it("a 403 on the read says the token does not reach the organization", async () => {
        new FakeServer()
            .respond("GET", `${PATH}/spaces`, { status: 200, body: { items: [] } })
            .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", PATH, apiError(403, "forbidden", "token from another org"))
            .install();

        build();

        expect(
            await screen.findByText(/does not reach this organization/),
        ).toBeInTheDocument();
    });

    it("enabling sends the If-Match of the version read and shows the module enabled", async () => {
        const server = serverDefault({ module: MODULE_OFF });
        build();

        await userEvent.click(await screen.findByRole("button", { name: "Enable Matrix module" }));

        await waitFor(() => expect(server.callsFor("PUT", PATH)).toHaveLength(1));
        const call = first(server.callsFor("PUT", PATH));
        expect(call.headers["if-match"]).toBe("1700");
        expect(call.body).toEqual({ enabled: true });
        expect(await screen.findByText("Module enabled. Only what arrives from now on is mirrored.")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disable module" })).toBeInTheDocument();
    });

    it("disabling asks for confirmation and only sends after it, with the If-Match of the read", async () => {
        const server = serverDefault({ module: MODULE_ON });
        build();

        await userEvent.click(await screen.findByRole("button", { name: "Disable module" }));
        const dialog = await dialogOpened();
        await waitForModalFocus();
        expect(server.callsFor("PUT", PATH)).toHaveLength(0);

        await userEvent.click(within(dialog).getByRole("button", { name: "Disable module" }));

        await waitFor(() => expect(server.callsFor("PUT", PATH)).toHaveLength(1));
        const call = first(server.callsFor("PUT", PATH));
        expect(call.headers["if-match"]).toBe("2400");
        expect(call.body).toEqual({ enabled: false });
    });

    it("412 shows the conflict sentence and re-reads the state", async () => {
        const server = new FakeServer()
            .respond("GET", `${PATH}/spaces`, { status: 200, body: { items: [] } })
            .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
            .respond("PUT", PATH, apiError(412, "version_conflict", "changed"))
            .respond("GET", PATH, { status: 200, body: MODULE_OFF })
            .install();
        build();

        await userEvent.click(await screen.findByRole("button", { name: "Enable Matrix module" }));

        expect(await screen.findByText(conflictMessage())).toBeInTheDocument();
        await waitFor(() =>
            expect(
                server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length,
            ).toBeGreaterThanOrEqual(2),
        );
    });

    it("the button stays locked while the save does not come back", async () => {
        let release: () => void = () => {};
        const pending = new Promise<void>((resolver) => {
            release = resolver;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
                const method = (init?.method ?? "GET").toUpperCase();
                if (method === "PUT" && url.endsWith(PATH)) {
                    await pending;
                    return { status: 200, ok: true, headers: new Headers(), text: async () => JSON.stringify(MODULE_ON) } as Response;
                }
                const body = url.includes("/spaces")
                    ? { items: [] }
                    : url.includes("/departments")
                      ? DEPARTMENTS
                      : MODULE_OFF;
                return { status: 200, ok: true, headers: new Headers(), text: async () => JSON.stringify(body) } as Response;
            }),
        );
        build();

        const button = await screen.findByRole("button", { name: "Enable Matrix module" });
        await userEvent.click(button);

        expect(await screen.findByRole("button", { name: "Enable Matrix module" })).toBeDisabled();
        await act(async () => {
            release();
        });
        expect(await screen.findByRole("button", { name: "Disable module" })).toBeInTheDocument();
    });

    it("401 in an open session triggers the session end", async () => {
        const end = vi.fn();
        setToken("poph_token_da_sessao");
        whenExpired(end);
        new FakeServer()
            .respond("GET", `${PATH}/spaces`, { status: 200, body: { items: [] } })
            .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
            .respond("GET", PATH, apiError(401, "invalid_token", "session dropped"))
            .install();

        build();

        await waitFor(() => expect(end).toHaveBeenCalled());
    });
});

describe("spaces by department", () => {
    it("with no space: each active department becomes a 'No space' row with both actions", async () => {
        serverDefault({ spaces: [] });

        build();

        const table = await screen.findByRole("table", { name: "Spaces by department" });
        expect(within(table).getAllByText("No space linked")).toHaveLength(2);
        expect(within(table).getAllByText("No space")).toHaveLength(2);
        expect(within(table).getAllByRole("button", { name: /Create automatic space/ })).toHaveLength(2);
        expect(within(table).getAllByRole("button", { name: /Link an existing space/ })).toHaveLength(2);
        expect(within(table).queryByText("Antigo")).toBeNull();
    });

    it("with no active department shows the empty state", async () => {
        serverDefault({ spaces: [], departments: { items: [], next_cursor: null } });

        build();

        expect(await screen.findByText("No active department")).toBeInTheDocument();
    });

    it("a row with a space shows the alias, the origin, the status and the disconnect button", async () => {
        serverDefault({ spaces: [SPACE_SUPPORT] });

        build();

        const row = await waitFor(() => rowFrom("Support"));
        expect(within(row).getByText("#dep_dep2:matrix-dev.local")).toBeInTheDocument();
        expect(within(row).getByText("Automatic (module)")).toBeInTheDocument();
        expect(within(row).getByText("Active")).toBeInTheDocument();
        expect(within(row).getByRole("button", { name: "Disconnect the space of department Support" })).toBeInTheDocument();
        expect(within(rowFrom("Sales")).getByText("No space")).toBeInTheDocument();
    });

    it("fixed operation rule: disconnecting only removes the link; room and history stay in Synapse", async () => {
        serverDefault({ spaces: [SPACE_SUPPORT] });

        build();

        expect(await screen.findByText("Operation rule")).toBeInTheDocument();
        expect(
            screen.getByText(/only removes the department link in the Harness/),
        ).toBeInTheDocument();
    });

    it("a listing error shows 'Try again' instead of the table", async () => {
        serverDefault({ spacesStatus: 500 });

        build();

        const block = await waitFor(() => {
            const b = section("Spaces by department");
            expect(within(b).getByText("Could not read the spaces")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByRole("button", { name: "Try again" })).toBeInTheDocument();
    });

    it("'Create auto' sends only the department (automatic space) and creates once", async () => {
        const server = serverDefault({ spaces: [] });
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Create automatic space for department Sales" }),
        );

        await waitFor(() => expect(server.callsFor("PUT", `${PATH}/spaces`)).toHaveLength(1));
        const call = first(server.callsFor("PUT", `${PATH}/spaces`));
        expect(call.body).toEqual({ department_id: "dep_1" });
        expect(await screen.findByText("Department space created.")).toBeInTheDocument();
    });

    it("'Link existing' opens the dialog; the id goes in the PUT and nothing creates a second space", async () => {
        const server = serverDefault({ spaces: [] });
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Link an existing space to department Sales" }),
        );
        const dialog = await dialogOpened();
        expect(within(dialog).getByText("Sales (dep_1)")).toBeInTheDocument();
        await userEvent.type(
            within(dialog).getByRole("textbox", { name: /Alias or room ID/ }),
            "!abc:matrix-dev.local",
        );
        await userEvent.click(within(dialog).getByRole("button", { name: "Link space" }));

        await waitFor(() => expect(server.callsFor("PUT", `${PATH}/spaces`)).toHaveLength(1));
        expect(first(server.callsFor("PUT", `${PATH}/spaces`)).body).toEqual({
            department_id: "dep_1",
            space: "!abc:matrix-dev.local",
        });
        expect(await screen.findByText("Existing space linked to the department.")).toBeInTheDocument();
    });

    it("canceling the dialog writes nothing", async () => {
        const server = serverDefault({ spaces: [] });
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Link an existing space to department Sales" }),
        );
        const dialog = await dialogOpened();
        await userEvent.type(
            within(dialog).getByRole("textbox", { name: /Alias or room ID/ }),
            "#vendas:matrix-dev.local",
        );
        await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

        await waitFor(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
        expect(server.callsFor("PUT", `${PATH}/spaces`)).toHaveLength(0);
    });

    it("'Link space' stays disabled while the field is empty (empty would create the automatic one)", async () => {
        serverDefault({ spaces: [] });
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Link an existing space to department Sales" }),
        );
        const dialog = await dialogOpened();
        expect(within(dialog).getByRole("button", { name: "Link space" })).toBeDisabled();
    });

    it("a server 409 appears inside the dialog with the instruction of what to do in Element", async () => {
        new FakeServer()
            .respond("GET", `${PATH}/spaces`, { status: 200, body: { items: [] } })
            .respond("GET", "/departments", { status: 200, body: DEPARTMENTS })
            .respond("PUT", `${PATH}/spaces`, apiError(409, "conflito", "invite the module bot and give it power 50"))
            .install();
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Link an existing space to department Support" }),
        );
        const dialog = await dialogOpened();
        await userEvent.type(
            within(dialog).getByRole("textbox", { name: /Alias or room ID/ }),
            "#suporte:matrix-dev.local",
        );
        await userEvent.click(within(dialog).getByRole("button", { name: "Link space" }));

        expect(
            await within(dialog).findByText("invite the module bot and give it power 50"),
        ).toBeInTheDocument();
    });

    it("disconnecting asks for confirmation, calls the department DELETE and says nothing was deleted", async () => {
        const server = serverDefault({ spaces: [SPACE_SUPPORT] });
        build();

        await userEvent.click(
            await screen.findByRole("button", { name: "Disconnect the space of department Support" }),
        );
        const dialog = await dialogOpened();
        await waitForModalFocus();
        expect(server.callsFor("DELETE", `${PATH}/spaces/dep_2`)).toHaveLength(0);
        expect(within(dialog).getByText(/Nothing is deleted in Element/)).toBeInTheDocument();

        await userEvent.click(within(dialog).getByRole("button", { name: "Disconnect space" }));

        await waitFor(() => expect(server.callsFor("DELETE", `${PATH}/spaces/dep_2`)).toHaveLength(1));
        expect(await screen.findByText("Space disconnected. Nothing was deleted in Element.")).toBeInTheDocument();
    });

    it("an archived department space appears marked, with no create button", async () => {
        serverDefault({
            spaces: [{ ...SPACE_SUPPORT, department_id: "dep_3", department_name: "Legacy" }],
            departments: { items: [DEPARTMENTS.items[1]], next_cursor: null },
        });

        build();

        const row = await waitFor(() => rowFrom("Legacy"));
        expect(within(row).getByText("Department archived")).toBeInTheDocument();
        expect(within(row).queryByRole("button", { name: /Create automatic space/ })).toBeNull();
    });
});

describe("Matrix labels", () => {
    afterEach(() => setLocale("en-US"));

    it("textos derivados acompanham o idioma ativo", () => {
        setLocale("en-US");
        expect(statusConnection(true)).toEqual({ value: "Connected" });
        expect(statusConnection(false).detail).toBe("the module retries on its own");
        expect(statusConnection(undefined).detail).toBe("not configured in this instance");
        expect(valueLag(1)).toBe("1 msg behind");
        expect(valueLag(142)).toBe("142 msgs behind");
        expect(valueFailures(2)).toBe("2 pending");
        expect(textOrigin("linked")).toBe("Linked (Element)");
        expect(conflictMessage()).toBe("The state changed between reading and saving, try again.");
        expect(messageSpace(new ApiError(404, "x", "cru"), "the department")).toBe(
            "Could not find the department.",
        );
    });

    it("shows the indicators, the columns, the statuses and the actions", async () => {
        serverDefault({ module: MODULE_ON, spaces: [SPACE_SUPPORT] });

        build();

        const block = await waitFor(() => {
            const b = section("Module in this organization");
            expect(within(b).getByText("Enabled")).toBeInTheDocument();
            return b;
        });
        expect(within(block).getByText("Connected")).toBeInTheDocument();
        expect(within(block).getByText("3 msgs behind")).toBeInTheDocument();
        expect(within(block).getByText("1 pending")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disable module" })).toBeInTheDocument();

        const table = await screen.findByRole("table", { name: "Spaces by department" });
        expect(within(table).getByRole("columnheader", { name: "Department" })).toBeInTheDocument();
        expect(within(table).getByRole("columnheader", { name: "Origin" })).toBeInTheDocument();
        expect(within(table).getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
        expect(within(table).getByText("Active")).toBeInTheDocument();
        expect(within(table).getByText("Automatic (module)")).toBeInTheDocument();
        expect(
            within(table).getByRole("button", { name: "Disconnect the space of department Support" }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("heading", { level: 2, name: "Spaces by department" }),
        ).toBeInTheDocument();
    });

    it("switches the open screen language without reloading", async () => {
        serverDefault({ module: MODULE_ON });

        build();

        expect(await screen.findByText("Enabled")).toBeInTheDocument();

        act(() => setLocale("pt-BR"));

        expect(await screen.findByText(translate("matrix.valueEnabled"))).toBeInTheDocument();
        expect(screen.queryByText("Enabled")).toBeNull();

        act(() => setLocale("en-US"));

        expect(await screen.findByText("Enabled")).toBeInTheDocument();
    });

    it("disabling asks for confirmation and the notice comes translated", async () => {
        serverDefault({ module: MODULE_ON });

        build();

        await userEvent.click(await screen.findByRole("button", { name: "Disable module" }));
        const dialog = await dialogOpened();
        await waitForModalFocus();
        expect(
            within(dialog).getByText("Disable the Matrix module in this organization?"),
        ).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeInTheDocument();

        await userEvent.click(within(dialog).getByRole("button", { name: "Disable module" }));

        expect(
            await screen.findByText(
                "Module disabled. Nothing was deleted: the rooms and spaces stay in Element.",
            ),
        ).toBeInTheDocument();
    });

    it("a disabled module and Synapse down appear translated", async () => {
        serverDefault({ module: { ...MODULE_ON, connected: false } });

        build();

        expect(
            await screen.findByText(/sending to Element is piling up in the queue/),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try reconnecting" })).toBeInTheDocument();
    });

    it("a read error and 'Try again' repeats the request", async () => {
        const server = serverDefault({ moduleStatus: 500 });

        build();

        const block = await waitFor(() => {
            const b = section("Module in this organization");
            expect(within(b).getByText("Could not read the module state")).toBeInTheDocument();
            return b;
        });
        const before = server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length;
        await userEvent.click(within(block).getByRole("button", { name: "Try again" }));

        await waitFor(() =>
            expect(
                server.callsFor("GET", PATH).filter((c) => !c.url.includes("/spaces")).length,
            ).toBeGreaterThan(before),
        );
    });

    it("creates a space and links an existing one", async () => {
        serverDefault({ module: MODULE_ON });

        build();

        const table = await screen.findByRole("table", { name: "Spaces by department" });
        const row = within(table)
            .getAllByRole("row")
            .find((cell) => within(cell).queryByText("Sales", { exact: true }) !== null);
        if (!row) throw new Error("no row for Sales");

        await userEvent.click(
            within(row).getByRole("button", { name: "Create automatic space for department Sales" }),
        );

        expect(await screen.findByText("Department space created.")).toBeInTheDocument();

        await userEvent.click(
            within(row).getByRole("button", { name: "Link an existing space to department Sales" }),
        );
        const dialog = await dialogOpened();
        await waitForModalFocus();
        expect(within(dialog).getByText("Link a department to an existing space")).toBeInTheDocument();
        expect(
            within(dialog).getByLabelText("Alias or room ID of the Matrix space"),
        ).toHaveAttribute("placeholder", "#alias:server or !id:server");
    });
});
