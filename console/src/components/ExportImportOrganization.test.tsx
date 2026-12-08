
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FakeServer, apiError } from "../testing/server";
import { ExportImportOrganization } from "../components/ExportImportOrganization";
import { LIMIT_IMPORT_BYTES } from "../api/backup";

const ORG = "org_1";
const NAME_FILE = "org-origem-backup-20261121-1118.json";
const CONTENT_FILE = JSON.stringify({ format: "poph-backup-org", format_version: 1 });

const REPORT = {
    org: { id: "org_1", created: false },
    with_conversations: false,
    tables: {
        agents: { inserted: 2, updated: 0 },
        products: { inserted: 0, updated: 3 },
        departments: { inserted: 0, updated: 0 },
    },
    total: 5,
    secrets_to_reenter: 1,
    index: { knowledge_base: { agents: 1, passages: 4 }, products: { passages: 2 } },
    notice: null,
};

const headerAttachment = { "content-disposition": `attachment; filename="${NAME_FILE}"` };

let clicks: string[] = [];
let createUrl: ReturnType<typeof vi.fn>;
let revokeUrl: ReturnType<typeof vi.fn>;
const urlOriginal = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };

beforeEach(() => {
    clicks = [];
    createUrl = vi.fn(() => "blob:teste");
    revokeUrl = vi.fn();
    URL.createObjectURL = createUrl as unknown as typeof URL.createObjectURL;
    URL.revokeObjectURL = revokeUrl as unknown as typeof URL.revokeObjectURL;
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
        clicks.push(this.download);
    });
});

afterEach(() => {
    URL.createObjectURL = urlOriginal.create;
    URL.revokeObjectURL = urlOriginal.revoke;
});

function build() {
    return render(<ExportImportOrganization org={ORG} />);
}

function fileJson(content = CONTENT_FILE, name = "backup.json", size?: number): File {
    const file = new File([content], name, { type: "application/json" });
    if (size !== undefined) {
        Object.defineProperty(file, "size", { value: size });
    }
    return file;
}

function fieldFile(): HTMLInputElement {
    const field = document.querySelector('input[type="file"]');
    if (!(field instanceof HTMLInputElement)) throw new Error("campo de arquivo ausente");
    return field;
}

async function choose(file: File) {
    await userEvent.upload(fieldFile(), file);
}

async function confirmImport() {
    await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Import now" }));
}

describe("backup in en-US", () => {
    it("shows the section, the report and the conflicts", async () => {
        new FakeServer()
            .respond("GET", "/backup", {
                status: 200,
                text: CONTENT_FILE,
                headers: headerAttachment,
            })
            .respond("POST", "/backup/import", { status: 200, body: REPORT })
            .install();
        build();

        expect(screen.getByRole("heading", { name: "Export and import the organization" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download organization file" })).toBeInTheDocument();
        expect(screen.getByRole("checkbox", { name: /Include conversations/ })).toBeInTheDocument();

        await userEvent.click(screen.getByRole("button", { name: "Download organization file" }));
        expect(await screen.findByText(`File "${NAME_FILE}" downloaded.`)).toBeInTheDocument();

        await choose(fileJson());
        await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
        const dialog = await screen.findByRole("dialog");
        await userEvent.click(within(dialog).getByRole("button", { name: "Import now" }));

        expect(await screen.findByText(/5 rows written: 2 new and 3 updated/)).toBeInTheDocument();
        expect(screen.getByText("Secrets to type again")).toBeInTheDocument();
        expect(screen.getByText(/1 integration arrived without the secret/)).toBeInTheDocument();
        expect(screen.getByText("Search ready")).toBeInTheDocument();
        const table = screen.getByRole("table", { name: "Rows written per table" });
        expect(within(table).getByText("Assistants")).toBeInTheDocument();
        expect(within(table).getByText("Products")).toBeInTheDocument();
    });

    it("translates the overwrite refusal and the table names", async () => {
        new FakeServer()
            .respond("POST", "/backup/import", {
                status: 409,
                body: {
                    code: "import_overwrites",
                    message: "cru",
                    details: {
                        tables: { agents: 1, products: 3 },
                        lines: 4,
                        examples: ["agents: bia", "products: pest_control"],
                    },
                },
            })
            .install();
        build();

        await choose(fileJson());
        await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
        const dialog = await screen.findByRole("dialog");
        await userEvent.click(within(dialog).getByRole("button", { name: "Import now" }));

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("This import will overwrite what already exists")).toBeInTheDocument();
        expect(within(alert).getByText(/4 rows in this organization would be updated/)).toBeInTheDocument();
        const table = within(alert).getByRole("table", { name: "Rows that would be overwritten per table" });
        expect(within(table).getByText("Assistants")).toBeInTheDocument();
        const list = within(alert).getByRole("list", { name: "Examples of what would be overwritten" });
        const items = within(list).getAllByRole("listitem");
        expect(items[0]).toHaveTextContent("Assistants: bia");
        expect(items[1]).toHaveTextContent("Products: pest_control");
        expect(within(alert).getByRole("button", { name: "Overwrite and import" })).toBeEnabled();
    });
});

describe("export", () => {
    it("without conversations: calls the route with no query and downloads with the name the server sent", async () => {
        const server = new FakeServer()
            .respond("GET", "/backup", { status: 200, text: CONTENT_FILE, headers: headerAttachment })
            .install();
        build();

        await userEvent.click(screen.getByRole("button", { name: "Download organization file" }));

        await waitFor(() => expect(clicks).toEqual([NAME_FILE]));
        const calls = server.callsFor("GET", "/backup");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toBe("/admin/v1/orgs/org_1/backup");
        expect(createUrl).toHaveBeenCalledTimes(1);
        expect(screen.getByText(`File "${NAME_FILE}" downloaded.`)).toBeInTheDocument();
    });

    it("with 'Include conversations' ticked: sends with_conversations=true", async () => {
        const server = new FakeServer()
            .respond("GET", "/backup", { status: 200, text: CONTENT_FILE, headers: headerAttachment })
            .install();
        build();

        const box = screen.getByRole("checkbox", { name: /Include conversations/ });
        expect(box).not.toBeChecked();
        await userEvent.click(box);
        expect(box).toBeChecked();
        await userEvent.click(screen.getByRole("button", { name: "Download organization file" }));

        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(server.callsFor("GET", "/backup")[0]?.url).toBe(
            "/admin/v1/orgs/org_1/backup?with_conversations=true",
        );
    });

    it("409 backup_incomplete explains what to do and offers no retry", async () => {
        new FakeServer()
            .respond("GET", "/backup", apiError(409, "backup_incomplete", "file with no content", { name: "catalog.png" }))
            .install();
        build();

        await userEvent.click(screen.getByRole("button", { name: "Download organization file" }));

        expect(
            await screen.findByText(/A file in this organization.s library is not on disk/),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
        expect(clicks).toHaveLength(0);
    });

    it("a server error on the download shows 'Try again' and the button redoes the export", async () => {
        let attempt = 0;
        const server = new FakeServer()
            .respond("GET", "/backup", () => {
                attempt += 1;
                return attempt === 1
                    ? apiError(500, "internal", "failure")
                    : { status: 200, text: CONTENT_FILE, headers: headerAttachment };
            })
            .install();
        build();

        await userEvent.click(screen.getByRole("button", { name: "Download organization file" }));
        const alert = await screen.findByRole("alert");
        await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));

        await waitFor(() => expect(clicks).toEqual([NAME_FILE]));
        expect(server.callsFor("GET", "/backup")).toHaveLength(2);
    });

    it("triggers no export or import when the section mounts", () => {
        const server = new FakeServer()
            .respond("GET", "/backup", { status: 200, text: CONTENT_FILE, headers: headerAttachment })
            .respond("POST", "/backup/import", { status: 200, body: REPORT })
            .install();
        build();

        expect(server.calls).toHaveLength(0);
    });
});

describe("import", () => {
    it("success: sends the file text as raw JSON and shows the report with secrets and index", async () => {
        const server = new FakeServer().respond("POST", "/backup/import", { status: 200, body: REPORT }).install();
        build();

        await choose(fileJson());
        expect(screen.getByText(/Chosen: backup\.json/)).toBeInTheDocument();
        await confirmImport();
        expect(await screen.findByText(/rows written: 2 new and 3 updated/)).toBeInTheDocument();

        const dispatch = server.callsFor("POST", "/backup/import")[0];
        expect(dispatch?.url).toBe("/admin/v1/orgs/org_1/backup/import");
        expect(dispatch?.headers["content-type"]).toBe("application/json");
        expect(dispatch?.raw).toBe(CONTENT_FILE);

        const table = screen.getByRole("table", { name: "Rows written per table" });
        expect(within(table).getByText("Assistants")).toBeInTheDocument();
        expect(within(table).getByText("Products")).toBeInTheDocument();
        expect(within(table).queryByText("Departments")).toBeNull();

        expect(screen.getByText("Secrets to type again")).toBeInTheDocument();
        expect(screen.getByText(/1 integration arrived without the secret/)).toBeInTheDocument();
        expect(screen.getByText(/assistant's Integrations tab/)).toBeInTheDocument();
        expect(screen.getByText("Search ready")).toBeInTheDocument();
        expect(screen.queryByText("Imported, index pending")).toBeNull();
    });

    it("index with no model: appears as imported with a pending index, not as an error", async () => {
        new FakeServer()
            .respond("POST", "/backup/import", {
                status: 200,
                body: {
                    ...REPORT,
                    secrets_to_reenter: 0,
                    index: { knowledge_base: { agents: 0, passages: 0 }, products: { passages: 0 } },
                    notice: "embedding model unavailable (model_int8.onnx)",
                },
            })
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        expect(await screen.findByText("Imported, index pending")).toBeInTheDocument();
        expect(screen.getByText(/poph kb reindex/)).toBeInTheDocument();
        expect(screen.queryByText(/model_int8/)).toBeNull();
        expect(screen.queryByText("Could not import")).toBeNull();
        expect(screen.queryByText("Secrets to type again")).toBeNull();
    });

    it("409 conflict: lists up to 5 conflicts, says 'and N more' and that nothing was written", async () => {
        new FakeServer()
            .respond(
                "POST",
                "/backup/import",
                apiError(409, "conflict", "conflito", {
                    conflicts: [
                        "agent bia (slug)",
                        "product p1 (name)",
                        "category c1 (name)",
                        "department d1 (name)",
                        "group g1 (name)",
                    ],
                    conflicts_more: 3,
                }),
            )
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("Import refused")).toBeInTheDocument();
        expect(within(alert).getByText(/Nothing was written/)).toBeInTheDocument();
        const list = within(alert).getByRole("list", { name: "Conflicts found" });
        const items = within(list).getAllByRole("listitem");
        expect(items).toHaveLength(6);
        expect(items[0]).toHaveTextContent("agent bia (slug)");
        expect(items[5]).toHaveTextContent("and 3 more");
        expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
    });

    it("400 file from another version: shows both versions", async () => {
        new FakeServer()
            .respond(
                "POST",
                "/backup/import",
                apiError(400, "invalid_backup", "unknown format version: 99", { version: 99, supported_version: 1 }),
            )
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("Invalid file")).toBeInTheDocument();
        expect(within(alert).getByText(/is version 99; this installation understands version 1/)).toBeInTheDocument();
        expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
    });

    it("400 corrupted file: clear message, without the raw API text", async () => {
        new FakeServer()
            .respond("POST", "/backup/import", apiError(400, "invalid_backup", "invalid JSON: EOF at line 1 column 1200"))
            .install();
        build();

        await choose(fileJson("{\"format\":"));
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText(/is not a valid backup of this installation/)).toBeInTheDocument();
        expect(alert.textContent).not.toMatch(/EOF/);
    });

    it("413 from the server: states the 64 MB limit and that nothing was written", async () => {
        new FakeServer().respond("POST", "/backup/import", apiError(413, "payload_too_large", "large")).install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("File too large")).toBeInTheDocument();
        expect(within(alert).getByText(/over 64 MB\. Nothing was written/)).toBeInTheDocument();
    });

    it("403 with 'Try again': the button asks for confirmation again and the second send works", async () => {
        let attempt = 0;
        const server = new FakeServer()
            .respond("POST", "/backup/import", () => {
                attempt += 1;
                return attempt === 1 ? apiError(403, "forbidden", "no permission") : { status: 200, body: REPORT };
            })
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText(/does not reach this organization/)).toBeInTheDocument();
        await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));

        const dialog = await screen.findByRole("dialog");
        await userEvent.click(within(dialog).getByRole("button", { name: "Import now" }));

        expect(await screen.findByText(/rows written/)).toBeInTheDocument();
        expect(server.callsFor("POST", "/backup/import")).toHaveLength(2);
    });

    it("a file above 64 MB is refused on the screen and nothing is sent", async () => {
        const server = new FakeServer().respond("POST", "/backup/import", { status: 200, body: REPORT }).install();
        build();

        await choose(fileJson(CONTENT_FILE, "large.json", LIMIT_IMPORT_BYTES + 1));

        expect(await screen.findByText(/above the 64 MB limit\. Nothing was sent/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: /Import file into this organization/ })).toBeDisabled();
        expect(server.callsFor("POST", "/backup/import")).toHaveLength(0);
    });

    it("with no file chosen, the import button stays off", () => {
        build();

        expect(screen.getByRole("button", { name: /Import file into this organization/ })).toBeDisabled();
    });

    it("Esc and 'Cancel' close the confirmation without sending anything", async () => {
        const server = new FakeServer().respond("POST", "/backup/import", { status: 200, body: REPORT }).install();
        build();

        await choose(fileJson());
        await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
        await screen.findByRole("dialog");
        await userEvent.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
        const dialog = await screen.findByRole("dialog");
        await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        expect(server.callsFor("POST", "/backup/import")).toHaveLength(0);
    });

    it("the confirmation explains that importing does not delete what already exists", async () => {
        build();

        await choose(fileJson());
        await userEvent.click(screen.getByRole("button", { name: /Import file into this organization/ }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText(/does not delete what already exists here/)).toBeInTheDocument();
    });
});

const DETAIL_OVERWRITES = {
    tables: { agents: 1, products: 3 },
    lines: 4,
    examples: ["agents: bia", "products: pest_control", "product_categories: Pest control"],
};

describe("overwrite refusal (HR-48e-4)", () => {
    it("(a) the refusal shows what would be overwritten, the total, the examples and the authorize button, without sending again", async () => {
        const server = new FakeServer()
            .respond(
                "POST",
                "/backup/import",
                apiError(409, "import_overwrites", "the import would update 4 row(s)", DETAIL_OVERWRITES),
            )
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("This import will overwrite what already exists")).toBeInTheDocument();
        expect(within(alert).getByText(/4 rows in this organization would be updated/)).toBeInTheDocument();
        expect(within(alert).getByText(/Nothing was written/)).toBeInTheDocument();

        const table = within(alert).getByRole("table", { name: "Rows that would be overwritten per table" });
        expect(within(table).getByText("Assistants")).toBeInTheDocument();
        expect(within(table).getByText("Products")).toBeInTheDocument();

        const list = within(alert).getByRole("list", { name: "Examples of what would be overwritten" });
        const items = within(list).getAllByRole("listitem");
        expect(items[0]).toHaveTextContent("Assistants: bia");
        expect(items[1]).toHaveTextContent("Products: pest_control");
        expect(items[2]).toHaveTextContent("Product categories: Pest control");

        expect(within(alert).getByRole("button", { name: "Overwrite and import" })).toBeEnabled();
        const sends = server.callsFor("POST", "/backup/import");
        expect(sends).toHaveLength(1);
        expect(sends[0]?.url).toBe("/admin/v1/orgs/org_1/backup/import");
    });

    it("(b) 'Overwrite and import' resends with ?overwrite=true and shows the 200 report", async () => {
        let attempt = 0;
        const server = new FakeServer()
            .respond("POST", "/backup/import", () => {
                attempt += 1;
                return attempt === 1
                    ? apiError(409, "import_overwrites", "the import would update 4 row(s)", DETAIL_OVERWRITES)
                    : { status: 200, body: REPORT };
            })
            .install();
        build();

        await choose(fileJson());
        await confirmImport();
        const alert = await screen.findByRole("alert");
        await userEvent.click(within(alert).getByRole("button", { name: "Overwrite and import" }));

        expect(await screen.findByText(/rows written: 2 new and 3 updated/)).toBeInTheDocument();
        const sends = server.callsFor("POST", "/backup/import");
        expect(sends).toHaveLength(2);
        expect(sends[1]?.url).toBe("/admin/v1/orgs/org_1/backup/import?overwrite=true");
        expect(sends[1]?.raw).toBe(CONTENT_FILE);
        expect(screen.queryByText("This import will overwrite what already exists")).toBeNull();
    });

    it("(c) a name conflict (409 conflict) does not offer overwriting", async () => {
        new FakeServer()
            .respond("POST", "/backup/import", apiError(409, "conflict", "conflito", { conflicts: ["agent bia (slug)"], conflicts_more: 0 }))
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText("Import refused")).toBeInTheDocument();
        expect(within(alert).queryByRole("button", { name: "Overwrite and import" })).toBeNull();
    });

    it("'Cancel' removes the refusal from the screen without sending anything again", async () => {
        const server = new FakeServer()
            .respond("POST", "/backup/import", apiError(409, "import_overwrites", "x", DETAIL_OVERWRITES))
            .install();
        build();

        await choose(fileJson());
        await confirmImport();
        const alert = await screen.findByRole("alert");
        await userEvent.click(within(alert).getByRole("button", { name: "Cancel" }));

        await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
        expect(server.callsFor("POST", "/backup/import")).toHaveLength(1);
    });

    it("the refusal with no details still appears with the warning and the button, with no table", async () => {
        new FakeServer()
            .respond("POST", "/backup/import", apiError(409, "import_overwrites", "x", null))
            .install();
        build();

        await choose(fileJson());
        await confirmImport();

        const alert = await screen.findByRole("alert");
        expect(within(alert).getByText(/0 rows in this organization would be updated/)).toBeInTheDocument();
        expect(within(alert).queryByRole("table")).toBeNull();
        expect(within(alert).getByRole("button", { name: "Overwrite and import" })).toBeInTheDocument();
    });
});
