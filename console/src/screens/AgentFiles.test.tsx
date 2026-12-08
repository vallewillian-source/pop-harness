
import { describe, expect, it } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { AgentFiles } from "./AgentFiles";

const ORG = "org_1";
const AGENT = "ag_1";
const LIMIT = 16 * 1024 * 1024;

const AGENT_JSON = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "",
    status: "active",
    default_department_id: "dep_1",
    human_handoff_enabled: false,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

type StoredFile = {
    id: string;
    org_id: string;
    agent_id: string;
    name: string;
    description: string;
    mime: string;
    size_bytes: number;
    sha256: string;
    created_at: number;
};

function file(partial: Partial<StoredFile> & { id: string; name: string }): StoredFile {
    return {
        org_id: ORG,
        agent_id: AGENT,
        description: "",
        mime: "application/pdf",
        size_bytes: 2048,
        sha256: "a".repeat(64),
        created_at: 1_700_000_000_000,
        ...partial,
    };
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/files`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route path="/orgs/:orgId/agents/:agentId/files" element={<AgentFiles />} />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

function serverWith(library: StoredFile[], send?: () => { status: number; body?: unknown }) {
    const state = { library: [...library] };
    const server = new FakeServer()
        .respond("POST", `/agents/${AGENT}/files`, (call) => {
            if (send) return send();
            const name = new URL(call.url, "http://x").searchParams.get("name") ?? "";
            const created = file({
                id: "arq_novo",
                name: name || "no name",
                mime: "image/png",
                size_bytes: 69,
            });
            state.library = [...state.library, created];
            return { status: 201, body: created };
        })
        .respond("DELETE", `/files/`, (call) => {
            const id = call.url.split("/files/")[1] ?? "";
            state.library = state.library.filter((a) => a.id !== id);
            return { status: 200, body: { deleted: true } };
        })
        .respond("GET", `/agents/${AGENT}/files`, () => ({
            status: 200,
            body: { items: state.library, next_cursor: null },
        }))
        .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Test Clinic", status: "active", version: 1 },
        });
    return server.install();
}

describe("File tab", () => {
    it("lists the assistant library and asks for up to 200 items", async () => {
        const server = serverWith([
            file({ id: "arq_1", name: "Price table", description: "Prices 2026", size_bytes: 3 * 1024 * 1024 }),
            file({ id: "arq_2", name: "Folder", mime: "image/png", size_bytes: 4096 }),
        ]);
        build();

        expect(await screen.findByText("Price table")).toBeInTheDocument();
        expect(screen.getByText("Folder")).toBeInTheDocument();
        expect(screen.getByText("Prices 2026")).toBeInTheDocument();
        expect(screen.getByText("3.0 MB")).toBeInTheDocument();
        expect(screen.getByText("4 KB")).toBeInTheDocument();
        expect(server.callsFor("GET", `/agents/${AGENT}/files`)[0]?.url).toContain("limit=200");
    });

    it("shows the empty state with the upload first file button", async () => {
        serverWith([]);
        build();

        expect(await screen.findByText("No file in the library")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Upload first file" })).toBeEnabled();
    });

    it("sends the file with name and description in the query and the body as binary", async () => {
        const server = serverWith([]);
        build();
        await screen.findByText("No file in the library");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Upload file" }));
        await waitForModalFocus();
        const chosen = new File([new Uint8Array(69)], "pixel.png", { type: "image/png" });
        const input = document.querySelector('input[type="file"]') as HTMLInputElement;
        await user.upload(input, chosen);
        await user.type(screen.getByLabelText(/Name shown to the customer/), "Clinic map");
        await user.type(screen.getByLabelText(/Description for the assistant/), "Use when they ask where it is");
        await user.click(within(document.querySelector('[role="dialog"]') as HTMLElement).getByRole("button", { name: "Upload file" }));

        await waitFor(() => expect(server.callsFor("POST", "/files").length).toBe(1));
        const send = server.callsFor("POST", "/files")[0];
        const parameters = new URL(send!.url, "http://x").searchParams;
        expect(parameters.get("filename")).toBe("pixel.png");
        expect(parameters.get("name")).toBe("Clinic map");
        expect(parameters.get("description")).toBe("Use when they ask where it is");
        expect(send!.headers["content-type"]).toBe("application/octet-stream");
        expect(send!.raw).toBe(chosen);
        expect(await screen.findByText("Clinic map")).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent('File "Clinic map" uploaded');
    });

    it("refuses a file above 16 MB before calling the API and states the size and the limit", async () => {
        const server = serverWith([]);
        build();
        await screen.findByText("No file in the library");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Upload file" }));
        await waitForModalFocus();
        const large = new File([new Uint8Array(LIMIT + 1024 * 1024)], "catalogo.pdf", {
            type: "application/pdf",
        });
        const input = document.querySelector('input[type="file"]') as HTMLInputElement;
        await user.upload(input, large);

        const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
        expect(await within(dialog).findByText(/over the 16 MB per-file limit by 1\.0 MB/)).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "Upload file" }));
        expect(server.callsFor("POST", "/files")).toHaveLength(0);
    });

    it("shows the reason the server returns when it refuses the file", async () => {
        serverWith([], () =>
            apiError(400, "validation_error", "field `file` is invalid", {
                field: "file",
                reason:
                    "file refused: the extension says PDF, but the content is not a PDF. Send the original file.",
            }),
        );
        build();
        await screen.findByText("No file in the library");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Upload file" }));
        await waitForModalFocus();
        const fake = new File(["oi"], "documento.pdf", { type: "application/pdf" });
        const input = document.querySelector('input[type="file"]') as HTMLInputElement;
        await user.upload(input, fake);
        const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
        await user.click(within(dialog).getByRole("button", { name: "Upload file" }));

        expect(await within(dialog).findByText(/the extension says PDF, but the content is not a PDF/)).toBeInTheDocument();
        expect(dialog).toBeInTheDocument();
    });

    it("removes with confirmation by name and takes the item out of the list", async () => {
        const server = serverWith([file({ id: "arq_1", name: "Price table" })]);
        build();
        await screen.findByText("Price table");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Delete file Price table" }));
        await waitForModalFocus();
        const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
        const confirmAction = within(dialog).getByRole("button", { name: "Delete file" });
        expect(confirmAction).toBeDisabled();

        await user.type(within(dialog).getByLabelText(/to confirm/), "Price table");
        expect(confirmAction).toBeEnabled();
        await user.click(confirmAction);

        await waitFor(() => expect(server.callsFor("DELETE", "/files/arq_1")).toHaveLength(1));
        await waitFor(() => expect(screen.queryByText("Price table")).not.toBeInTheDocument());
    });

    it("uses the common assistant header and the library as a flat section, with no card", async () => {
        serverWith([file({ id: "arq_1", name: "Price table" })]);
        const { container } = build();

        expect(await screen.findByRole("heading", { level: 1, name: "Beatriz" })).toBeInTheDocument();
        expect(await screen.findByText("Assistant · Test Clinic")).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "File library" })).toBeInTheDocument();
        expect(await screen.findByText("Price table")).toBeInTheDocument();
        expect(container.querySelector(".sofa-card")).toBeNull();
    });
});

describe("File library", () => {
    it("lists the library with the size and the count in the language format", async () => {
        serverWith([
            file({
                id: "arq_1",
                name: "Price table",
                description: "Prices 2026",
                size_bytes: 3 * 1024 * 1024,
            }),
        ]);
        build();

        expect(await screen.findByText("Price table")).toBeInTheDocument();
        expect(screen.getByRole("columnheader", { name: "File" })).toBeInTheDocument();
        expect(screen.getByRole("columnheader", { name: "Type" })).toBeInTheDocument();
        expect(screen.getByRole("columnheader", { name: "Size" })).toBeInTheDocument();
        expect(screen.getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
        expect(screen.getByText("3.0 MB")).toBeInTheDocument();
        expect(screen.getByText("1 file")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Delete file Price table" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Assistant · Test Clinic")).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "File library" })).toBeInTheDocument();
    });

    it("shows the empty state with the upload first file button", async () => {
        serverWith([]);
        build();

        expect(await screen.findByText("No file in the library")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Upload first file" })).toBeEnabled();
    });

    it("refuses the file above 16 MB and sends with the metadata", async () => {
        const server = serverWith([]);
        build();
        await screen.findByText("No file in the library");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Upload file" }));
        await waitForModalFocus();
        const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
        expect(within(dialog).getByText("Upload file to the assistant")).toBeInTheDocument();

        const large = new File([new Uint8Array(LIMIT + 1024 * 1024)], "catalog.pdf", {
            type: "application/pdf",
        });
        const input = document.querySelector('input[type="file"]') as HTMLInputElement;
        await user.upload(input, large);
        expect(
            await within(dialog).findByText(/over the 16 MB per-file limit by 1\.0 MB/),
        ).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "Upload file" }));
        expect(server.callsFor("POST", "/files")).toHaveLength(0);

        const pequeno = new File([new Uint8Array(69)], "pixel.png", { type: "image/png" });
        await user.upload(input, pequeno);
        await user.type(
            within(dialog).getByLabelText(/Name shown to the customer/),
            "Clinic map",
        );
        expect(
            within(dialog).getByText(/Chosen: pixel\.png · 0\.0 MB \(within the 16 MB limit\)/),
        ).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: "Upload file" }));

        await waitFor(() => expect(server.callsFor("POST", "/files").length).toBe(1));
        expect(await screen.findByText("Clinic map")).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent('File "Clinic map" uploaded');
    });

    it("removes with confirmation by name and warns in the list", async () => {
        const server = serverWith([file({ id: "arq_1", name: "Price table" })]);
        build();
        await screen.findByText("Price table");
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "Delete file Price table" }));
        await waitForModalFocus();
        const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
        expect(within(dialog).getByText("Delete file?")).toBeInTheDocument();
        const confirmAction = within(dialog).getByRole("button", { name: "Delete file" });
        expect(confirmAction).toBeDisabled();

        await user.type(within(dialog).getByRole("textbox"), "Price table");
        await user.click(confirmAction);

        await waitFor(() => expect(server.callsFor("DELETE", "/files/arq_1")).toHaveLength(1));
        await waitFor(() => expect(screen.queryByText("Price table")).not.toBeInTheDocument());
        expect(screen.getByRole("status")).toHaveTextContent('File "Price table" removed');
    });
});
