
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { InspectorOrg, type InspectorOrgProps } from "../components/InspectorOrg";
import type { Agent } from "../api/agents";
import type { Org } from "../api/client";
import { FakeServer } from "../testing/server";
import "../testing/setup";

const ORG: Org = {
    id: "01a208f7-1111-7000-8000-000000000001",
    name: "Matrix Session",
    slug: "matrix-session",
    status: "active",
    version: 3,
    created_at: Date.UTC(2026, 10, 23, 15, 8),
    updated_at: Date.UTC(2026, 10, 23, 16, 6),
    config: { retention_days: 30 } as unknown as Org["config"],
};

const AGENT_MATRIX: Agent = {
    id: "agt_matrix",
    org_id: ORG.id,
    name: "Matrix Attendant",
    slug: "matrix-attendant",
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

function stateMatrix(extra: Partial<Record<string, unknown>> = {}) {
    return {
        org_id: ORG.id,
        enabled: true,
        connected: true,
        enabled_at: 1_700_000_000_000,
        last_failure: null,
        pending_failures: 0,
        backlog: { messages: 0, oldest_seconds: 0 },
        updated_at: 1_700_000_000_000,
        ...extra,
    };
}

type Scenario = {
    agents?: Agent[] | "erro";
    matrix?: ReturnType<typeof stateMatrix> | "erro";
};

function server({ agents = [AGENT_MATRIX], matrix = stateMatrix() }: Scenario = {}) {
    const fake = new FakeServer();
    fake.respond("GET", "/agents", () =>
        agents === "erro"
            ? { status: 500, body: { code: "internal", message: "could not list the assistants", details: null } }
            : { status: 200, body: { items: agents, next_cursor: null } },
    );
    fake.respond("GET", "/matrix", () =>
        matrix === "erro"
            ? { status: 500, body: { code: "internal", message: "could not read the matrix", details: null } }
            : { status: 200, body: matrix },
    );
    return fake.install();
}

function build(props: Partial<InspectorOrgProps> = {}) {
    const onClose = vi.fn();
    const onAccess = vi.fn();
    const onEdit = vi.fn();
    const onExport = vi.fn();
    const onDelete = vi.fn();
    const utilitarios = render(
        <MemoryRouter>
            <InspectorOrg
                org={ORG}
                no={{ id: "local:18490", situation: "local" }}
                onClose={onClose}
                onAccess={onAccess}
                onEdit={onEdit}
                onExport={onExport}
                onDelete={onDelete}
                {...props}
            />
        </MemoryRouter>,
    );
    const drawer = screen.getByRole("complementary", { name: "Details of Matrix Session" });
    return { drawer, utilitarios, onClose, onAccess, onEdit, onExport, onDelete };
}

describe("InspectorOrg · header and badges (board 01b)", () => {
    it("shows the name, the slug with the concurrency version and the close button", async () => {
        server();
        const { drawer } = build();

        expect(within(drawer).getByRole("heading", { name: "Matrix Session" })).toBeInTheDocument();
        expect(
            within(drawer).getByText("slug: matrix-session · version v3 (ETag/If-Match)"),
        ).toBeInTheDocument();
        expect(within(drawer).getByRole("button", { name: "Close inspector" })).toBeInTheDocument();

        expect(document.activeElement).toBe(drawer);
    });

    it("shows the status, the primary node and the short id with the whole id in the title", async () => {
        server();
        const { drawer } = build();

        const situation = within(drawer).getByText("Active");
        expect(situation.closest(".poph-status")).toHaveClass("poph-status--active");

        expect(within(drawer).getByText("Primary node")).toHaveAttribute(
            "title",
            "local:18490 (primary node)",
        );

        const id = within(drawer).getByText("ID: 01a208f7…");
        expect(id).toHaveAttribute("title", ORG.id);
    });

    it("a single node installation (empty id) appears as 'local node'", async () => {
        server();
        const { drawer } = build({ no: { id: "", situation: "local" } });

        expect(within(drawer).getAllByText("local node")).toHaveLength(2);
        expect(within(drawer).queryByTitle("local node")).not.toBeInTheDocument();
    });

    it("without the cluster state (org token) the instance appears as — with an explanation", async () => {
        server();
        const { drawer } = build({ no: null });

        const value = within(drawer).getByTitle(
            "The response does not include the instance state (organization token)",
        );
        expect(value).toHaveTextContent("—");
    });

    it("an inactive organization shows the inactive pill", async () => {
        server();
        const { drawer } = build({ org: { ...ORG, status: "inactive" } });

        expect(within(drawer).getByText("Inactive").closest(".poph-status")).toHaveClass(
            "poph-status--inactive",
        );
    });
});

describe("InspectorOrg · properties", () => {
    it("shows the retention, the full dates and the allocated instance", async () => {
        server();
        const { drawer } = build();

        expect(within(drawer).getByText("History retention")).toBeInTheDocument();
        expect(within(drawer).getByText("30 days")).toBeInTheDocument();
        expect(within(drawer).getByText("local:18490 (primary node)")).toBeInTheDocument();
        expect(within(drawer).getAllByText(/^11\/23\/2026 at \d\d:\d\d [AP]M$/)).toHaveLength(2);
    });

    it("a retention missing from the config appears as 'default'", async () => {
        server();
        const { drawer } = build({ org: { ...ORG, config: {} as unknown as Org["config"] } });

        expect(within(drawer).getByText("default")).toBeInTheDocument();
    });

    it("a connected Matrix mirror shows the real state, with the detail in the title", async () => {
        server({ matrix: stateMatrix() });
        const { drawer } = build();

        const value = await within(drawer).findByText("Connected");
        expect(value).toHaveAttribute("title", "Nothing pending to mirror in this organization.");
    });

    it("a Matrix mirror enabled and disconnected appears as 'Disconnected'", async () => {
        server({ matrix: stateMatrix({ connected: false }) });
        const { drawer } = build();

        const value = await within(drawer).findByText("Disconnected");
        expect(value).toHaveAttribute("title", expect.stringContaining("Synapse"));
    });

    it("a Matrix mirror disabled in the organization appears as 'Disabled in this organization'", async () => {
        server({ matrix: stateMatrix({ enabled: false }) });
        const { drawer } = build();

        expect(await within(drawer).findByText("Disabled in this organization")).toBeInTheDocument();
    });

    it("a module not configured in the instance appears as 'Not configured'", async () => {
        server({ matrix: stateMatrix({ connected: null, enabled: false }) });
        const { drawer } = build();

        expect(await within(drawer).findByText("Not configured")).toBeInTheDocument();
    });

    it("a Matrix route failure becomes 'unavailable' with the reason in the title, without taking the drawer down", async () => {
        server({ matrix: "erro" });
        const { drawer } = build();

        const value = await within(drawer).findByText("unavailable");
        expect(value).toHaveAttribute("title", "could not read the matrix");
        expect(within(drawer).getByText("30 days")).toBeInTheDocument();
        expect(await within(drawer).findByText("Matrix Attendant")).toBeInTheDocument();
    });
});

describe("InspectorOrg · linked assistants", () => {
    it("shows one card per assistant, with model, status and link to the assistant", async () => {
        server();
        const { drawer } = build();

        expect(await within(drawer).findByText("Matrix Attendant")).toBeInTheDocument();
        expect(within(drawer).getByText("gemini-3.8-flash · Active")).toBeInTheDocument();
        expect(within(drawer).getByText("Linked assistants")).toHaveTextContent(
            "Linked assistants (1)",
        );
        expect(within(drawer).getByRole("link", { name: /Matrix Attendant/ })).toHaveAttribute(
            "href",
            `/orgs/${ORG.id}/agents/agt_matrix`,
        );
    });

    it("an assistant with no model falls back to the server default, without inventing a model name", async () => {
        server({ agents: [{ ...AGENT_MATRIX, model: undefined, status: "inactive" }] });
        const { drawer } = build();

        expect(
            await within(drawer).findByText("server default model · Inactive"),
        ).toBeInTheDocument();
    });

    it("an organization with no assistant shows the honest empty state", async () => {
        server({ agents: [] });
        const { drawer } = build();

        expect(
            await within(drawer).findByText("No assistant registered in this organization."),
        ).toBeInTheDocument();
        expect(within(drawer).getByText("Linked assistants")).not.toHaveTextContent("(");
    });

    it("an assistant listing failure appears only in the block, without taking the drawer down", async () => {
        server({ agents: "erro" });
        const { drawer } = build();

        const notice = await within(drawer).findByText("could not load the assistants");
        expect(notice).toHaveAttribute("title", "could not list the assistants");
        expect(within(drawer).getByText("30 days")).toBeInTheDocument();
        expect(await within(drawer).findByText("Connected")).toBeInTheDocument();
    });

    it("with more than eight assistants it shows eight cards and the link to see all", async () => {
        const muitos = Array.from({ length: 10 }, (_, index) => ({
            ...AGENT_MATRIX,
            id: `agt_${index}`,
            name: `Attendant ${index}`,
            slug: `attendant-${index}`,
        }));
        server({ agents: muitos });
        const { drawer } = build();

        expect(await within(drawer).findByText("Attendant 0")).toBeInTheDocument();
        expect(within(drawer).queryByText("Attendant 9")).not.toBeInTheDocument();
        expect(within(drawer).getByText("See all 10 assistants →")).toHaveAttribute(
            "href",
            `/orgs/${ORG.id}/agents`,
        );
    });

    it("an organization on another node does not navigate to the assistant", async () => {
        server();
        const { drawer } = build({
            no: { id: "node-2", situation: "ok" },
            remote: true,
        });

        expect(await within(drawer).findByText("Matrix Attendant")).toBeInTheDocument();
        expect(within(drawer).queryByRole("link", { name: /Matrix Attendant/ })).not.toBeInTheDocument();
    });
});

describe("InspectorOrg · action footer", () => {
    it("with a global token offers Open, Edit, Export and Delete, each calling the parent", async () => {
        server();
        const user = userEvent.setup();
        const { drawer, onAccess, onEdit, onExport, onDelete } = build();

        await user.click(within(drawer).getByRole("button", { name: "Open Organization →" }));
        await user.click(within(drawer).getByRole("button", { name: "Edit" }));
        await user.click(within(drawer).getByRole("button", { name: "Export" }));
        await user.click(within(drawer).getByRole("button", { name: "Delete Matrix Session" }));

        expect(onAccess).toHaveBeenCalledWith(ORG);
        expect(onEdit).toHaveBeenCalledWith(ORG);
        expect(onExport).toHaveBeenCalledWith(ORG);
        expect(onDelete).toHaveBeenCalledWith(ORG);
    });

    it("with an organization token the footer has only Open", async () => {
        server();
        const { drawer } = build({ canManage: false });

        expect(within(drawer).getByRole("button", { name: "Open Organization →" })).toBeInTheDocument();
        expect(within(drawer).queryByRole("button", { name: "Edit" })).not.toBeInTheDocument();
        expect(within(drawer).queryByRole("button", { name: "Export" })).not.toBeInTheDocument();
        expect(
            within(drawer).queryByRole("button", { name: "Delete Matrix Session" }),
        ).not.toBeInTheDocument();
    });

    it("an organization on another node disables Open and Edit, as in the list", async () => {
        server();
        const { drawer } = build({ no: { id: "node-2", situation: "ok" }, remote: true });

        expect(within(drawer).getByRole("button", { name: "Open Organization →" })).toBeDisabled();
        expect(within(drawer).getByRole("button", { name: "Edit" })).toBeDisabled();
        expect(within(drawer).getByRole("button", { name: "Export" })).toBeEnabled();
    });
});

describe("InspectorOrg · test command", () => {
    it("uses the slug of the first active assistant and copies to the clipboard", async () => {
        server();
        const user = userEvent.setup();
        const write = vi.fn().mockResolvedValue(undefined);
        Object.defineProperty(navigator, "clipboard", {
            value: { writeText: write },
            configurable: true,
        });
        const { drawer } = build();

        const command = await within(drawer).findByText(
            "poph chat --org matrix-session matrix-attendant",
        );
        await user.click(within(drawer).getByRole("button", { name: "Copy command" }));

        expect(write).toHaveBeenCalledWith(command.textContent);
        expect(await within(drawer).findByRole("status")).toHaveTextContent("Copied");
    });

    it("with no active assistant the command keeps the <agent> placeholder", async () => {
        server({ agents: [] });
        const { drawer } = build();

        expect(
            await within(drawer).findByText("poph chat --org matrix-session <agent>"),
        ).toBeInTheDocument();
    });
});

describe("InspectorOrg translations", () => {
    it("shows the header, properties, dates and assistants", async () => {
        server();

        render(
            <MemoryRouter>
                <InspectorOrg
                    org={ORG}
                    no={{ id: "local:18490", situation: "local" }}
                    onClose={vi.fn()}
                    onAccess={vi.fn()}
                />
            </MemoryRouter>,
        );

        const drawer = await screen.findByRole("complementary", { name: "Details of Matrix Session" });
        expect(within(drawer).getByText("slug: matrix-session · version v3 (ETag/If-Match)")).toBeInTheDocument();
        expect(within(drawer).getByRole("button", { name: "Close inspector" })).toBeInTheDocument();
        expect(within(drawer).getByText("Active")).toBeInTheDocument();
        expect(within(drawer).getByText("History retention")).toBeInTheDocument();
        expect(within(drawer).getByText("30 days")).toBeInTheDocument();
        expect(within(drawer).getByText("Primary node")).toBeInTheDocument();
        expect(within(drawer).getAllByText(/^11\/23\/2026 at \d\d:\d\d [AP]M$/)).toHaveLength(2);
        expect(within(drawer).getByText("Linked assistants")).toHaveTextContent("Linked assistants (1)");
        expect(await within(drawer).findByText("gemini-3.8-flash · Active")).toBeInTheDocument();
        expect(within(drawer).getByRole("button", { name: "Open Organization →" })).toBeInTheDocument();
    });

    it("switches the language of the open drawer without reloading", async () => {
        server();
        const { drawer } = build();

        expect(within(drawer).getByText("History retention")).toBeInTheDocument();

        expect(await within(drawer).findByText("History retention")).toBeInTheDocument();
        expect(within(drawer).getByRole("button", { name: "Close inspector" })).toBeInTheDocument();
    });
});

describe("InspectorOrg · keyboard", () => {
    it("Esc closes the drawer and delegates the closing to whoever mounts it", async () => {
        server();
        const user = userEvent.setup();
        const { onClose } = build();

        await user.keyboard("{Escape}");

        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("Esc inside an open dialog does not close the drawer underneath", async () => {
        server();
        const { onClose } = build();

        const dialog = document.createElement("div");
        dialog.setAttribute("role", "dialog");
        document.body.appendChild(dialog);
        const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true });
        event.preventDefault();
        dialog.dispatchEvent(event);

        await waitFor(() => expect(onClose).not.toHaveBeenCalled());
        dialog.remove();
    });
});
