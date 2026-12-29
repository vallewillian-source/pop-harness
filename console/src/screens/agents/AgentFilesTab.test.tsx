import { beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { SessionProvider } from "../../session/Session";
import {
    AgentWorkspaceProvider,
    type AgentWorkspaceValue,
} from "../../components/agents/agentData";
import { setLocale } from "../../i18n";
import { ApiError } from "../../api/client";
import type { LibraryFile } from "../../api/files";
import { AgentFilesTab } from "./AgentFilesTab";

const ORG = "org_1";
const AGENT = "ag_1";
const SESSION_KEY = "poph-console.sessao";

function file(partial: Partial<LibraryFile> & { id: string; name: string }): LibraryFile {
    return {
        org_id: ORG,
        agent_id: AGENT,
        description: "",
        mime: "application/pdf",
        size_bytes: 1024 * 1024,
        sha256: "a".repeat(64),
        created_at: 1_700_000_000,
        ...partial,
    };
}

const mocks = vi.hoisted(() => ({
    deleteDocument: vi.fn(async (_org: string, _agent: string, _id: string) => undefined),
}));

vi.mock("../../api/files", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/files")>();
    return {
        ...actual,
        listFiles: vi.fn(async () => []),
    };
});

vi.mock("../../api/documentFields", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/documentFields")>();
    return {
        ...actual,
        deleteDocument: mocks.deleteDocument,
    };
});

vi.mock("../../components/documents/DocumentFieldsModal", () => ({
    DocumentFieldsModal: ({
        open,
        file: target,
        readOnly,
        onClose,
    }: {
        open: boolean;
        file: { id: string; name: string } | null;
        readOnly?: boolean;
        onClose: () => void;
    }) =>
        open && target !== null ? (
            <div role="dialog" aria-label="Variable data">
                <span>{target.name}</span>
                <span>{readOnly ? "Read only" : "Editable"}</span>
                <button type="button" onClick={onClose}>
                    Close variable data
                </button>
            </div>
        ) : null,
}));

function prepareSession(level: "admin" | "read"): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "pophg_test",
            scope: "global",
            orgs: [{ id: ORG, name: "Example" }],
            kind: "token",
            role: null,
            level,
            user: null,
        }),
    );
}

function workspace(
    files: LibraryFile[],
    replaceFiles: (next: LibraryFile[]) => void,
): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT,
        org: null,
        agent: {
            id: AGENT,
            org_id: ORG,
            name: "Bia Atendente",
            slug: "bia-atendente",
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 4,
            created_at: 1,
            updated_at: 1,
        },
        agents: [],
        instructions: null,
        integrations: [],
        groups: [],
        files,
        tests: [],
        departments: [],
        loading: false,
        error: null,
        reload: () => undefined,
        replaceAgent: () => undefined,
        replaceInstructions: () => undefined,
        replaceIntegrations: () => undefined,
        replaceGroups: () => undefined,
        replaceFiles,
        replaceTests: () => undefined,
        refreshFiles: async () => undefined,
        refreshGroups: async () => undefined,
        refreshTests: async () => undefined,
    };
}

function Harness({ initial }: { initial: LibraryFile[] }) {
    const [files, setFiles] = useState<LibraryFile[]>(initial);
    return (
        <AgentWorkspaceProvider value={workspace(files, setFiles)}>
            <AgentFilesTab />
        </AgentWorkspaceProvider>
    );
}

function build(initial: LibraryFile[], level: "admin" | "read" = "admin") {
    prepareSession(level);
    return render(
        <SessionProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/files`]}>
                <ConsoleModeProvider>
                    <Harness initial={initial} />
                </ConsoleModeProvider>
            </MemoryRouter>
        </SessionProvider>,
    );
}

describe("AgentFilesTab", () => {
    beforeEach(() => {
        window.sessionStorage.clear();
        window.localStorage.clear();
        setLocale("en-US");
        mocks.deleteDocument.mockReset();
        mocks.deleteDocument.mockResolvedValue(undefined);
    });

    it("shows the banner, the table and the file size", () => {
        build([
            file({
                id: "arq_1",
                name: "tabela-valores-2026.pdf",
                description: "Send when the customer asks for specific prices",
                size_bytes: Math.round(1.4 * 1024 * 1024),
            }),
        ]);
        expect(screen.getByText("The assistant only sends files listed here.")).toBeDefined();
        expect(screen.getByRole("button", { name: "Upload file" })).toBeDefined();
        expect(screen.getAllByText("tabela-valores-2026.pdf").length).toBeGreaterThan(0);
        expect(screen.getByText("PDF")).toBeDefined();
        expect(
            screen.getByText("Send when the customer asks for specific prices"),
        ).toBeDefined();
        expect(screen.getByText("1.4 MB")).toBeDefined();
        expect(screen.getByText("1 file · Limit 16 MB per file")).toBeDefined();
        expect(
            screen.getByRole("button", { name: /Edit name and description/ }).hasAttribute("disabled"),
        ).toBe(true);
    });

    it("shows the variable data action only for PDF files", () => {
        build([
            file({ id: "arq_pdf", name: "proposal.pdf" }),
            file({ id: "arq_png", name: "photo.png", mime: "image/png" }),
        ]);
        expect(
            screen.getByRole("button", { name: "Variable data for proposal.pdf" }),
        ).toBeDefined();
        expect(
            screen.queryByRole("button", { name: "Variable data for photo.png" }),
        ).toBeNull();
    });

    it("opens variable data in edit mode for writers and returns focus to the row", async () => {
        const user = userEvent.setup();
        build([file({ id: "arq_1", name: "proposal.pdf" })], "admin");
        const trigger = screen.getByRole("button", { name: "Variable data for proposal.pdf" });
        await user.click(trigger);

        const dialog = screen.getByRole("dialog", { name: "Variable data" });
        expect(within(dialog).getByText("proposal.pdf")).toBeDefined();
        expect(within(dialog).getByText("Editable")).toBeDefined();

        await user.click(within(dialog).getByRole("button", { name: "Close variable data" }));
        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "Variable data" })).toBeNull();
        });
        await waitFor(() => {
            expect(trigger).toHaveFocus();
        });
    });

    it("opens variable data in read-only mode for readers", async () => {
        const user = userEvent.setup();
        build([file({ id: "arq_1", name: "proposal.pdf" })], "read");
        await user.click(screen.getByRole("button", { name: "Variable data for proposal.pdf" }));
        const dialog = screen.getByRole("dialog", { name: "Variable data" });
        expect(within(dialog).getByText("Read only")).toBeDefined();
    });

    it("deletes the file after confirmation", async () => {
        const user = userEvent.setup();
        build([file({ id: "arq_1", name: "preparo-jejum.pdf" })]);
        await user.click(screen.getByRole("button", { name: "Delete preparo-jejum.pdf" }));
        await waitFor(() => {
            expect(screen.getByText("Delete this file?")).toBeDefined();
        });
        await user.click(screen.getByRole("button", { name: "Delete file" }));
        await waitFor(() => {
            expect(mocks.deleteDocument).toHaveBeenCalledWith(ORG, AGENT, "arq_1");
        });
        await waitFor(() => {
            expect(screen.queryByText("preparo-jejum.pdf")).toBeNull();
        });
        expect(screen.getByText("File deleted.")).toBeDefined();
    });

    it("blocks deletion and lists the flows using the document", async () => {
        mocks.deleteDocument.mockRejectedValueOnce(
            new ApiError(409, "document_in_use", "this document is used by an active flow or execution", {
                flows: [{ flow_id: "flow_1", name: "Proposal follow-up" }],
            }),
        );
        const user = userEvent.setup();
        build([file({ id: "arq_1", name: "proposal.pdf" })]);
        await user.click(screen.getByRole("button", { name: "Delete proposal.pdf" }));
        await waitFor(() => {
            expect(screen.getByText("Delete this file?")).toBeDefined();
        });
        await user.click(screen.getByRole("button", { name: "Delete file" }));
        const dialog = await screen.findByRole("dialog", { name: "This document is in use" });
        expect(within(dialog).getByText("Proposal follow-up")).toBeDefined();
        expect(screen.getAllByText("proposal.pdf").length).toBeGreaterThan(0);
        expect(screen.queryByText("File deleted.")).toBeNull();
    });

    it("shows the empty state when there are no files", () => {
        build([]);
        expect(screen.getByText("No files in the library")).toBeDefined();
        expect(screen.getByRole("button", { name: "Send first file" })).toBeDefined();
    });
});
