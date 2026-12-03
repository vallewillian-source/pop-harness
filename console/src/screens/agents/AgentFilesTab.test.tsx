import { beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import {
    AgentWorkspaceProvider,
    type AgentWorkspaceValue,
} from "../../components/agents/agentData";
import { setLocale } from "../../i18n";
import type { LibraryFile } from "../../api/files";
import { AgentFilesTab } from "./AgentFilesTab";

const ORG = "org_1";
const AGENT = "ag_1";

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
    deleteFile: vi.fn(async (_org: string, _agent: string, _id: string) => undefined),
}));

vi.mock("../../api/files", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/files")>();
    return {
        ...actual,
        listFiles: vi.fn(async () => []),
        deleteFile: mocks.deleteFile,
    };
});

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

function build(initial: LibraryFile[]) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/files`]}>
            <ConsoleModeProvider>
                <Harness initial={initial} />
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

describe("AgentFilesTab", () => {
    beforeEach(() => {
        setLocale("pt-BR");
        mocks.deleteFile.mockClear();
    });

    it("mostra o banner, a tabela e o tamanho do arquivo", () => {
        build([
            file({
                id: "arq_1",
                name: "tabela-valores-2026.pdf",
                description: "Enviar quando o cliente pedir valores particulares",
                size_bytes: Math.round(1.4 * 1024 * 1024),
            }),
        ]);
        expect(screen.getByText("O agente só envia ao cliente os arquivos desta lista.")).toBeDefined();
        expect(screen.getByRole("button", { name: "Enviar arquivo" })).toBeDefined();
        expect(screen.getAllByText("tabela-valores-2026.pdf").length).toBeGreaterThan(0);
        expect(screen.getByText("PDF")).toBeDefined();
        expect(
            screen.getByText("Enviar quando o cliente pedir valores particulares"),
        ).toBeDefined();
        expect(screen.getByText("1,4 MB")).toBeDefined();
        expect(screen.getByText("1 arquivo · Limite de 16 MB por arquivo")).toBeDefined();
        expect(
            screen.getByRole("button", { name: /Editar nome e descrição/ }).hasAttribute("disabled"),
        ).toBe(true);
    });

    it("exclui o arquivo depois da confirmação", async () => {
        const user = userEvent.setup();
        build([file({ id: "arq_1", name: "preparo-jejum.pdf" })]);
        await user.click(screen.getByRole("button", { name: "Excluir preparo-jejum.pdf" }));
        await waitFor(() => {
            expect(screen.getByText("Excluir este arquivo?")).toBeDefined();
        });
        await user.click(screen.getByRole("button", { name: "Excluir arquivo" }));
        await waitFor(() => {
            expect(mocks.deleteFile).toHaveBeenCalledWith(ORG, AGENT, "arq_1");
        });
        await waitFor(() => {
            expect(screen.queryByText("preparo-jejum.pdf")).toBeNull();
        });
        expect(screen.getByText("Arquivo excluído.")).toBeDefined();
    });

    it("mostra o estado vazio quando não há arquivos", () => {
        build([]);
        expect(screen.getByText("Nenhum arquivo na biblioteca")).toBeDefined();
        expect(screen.getByRole("button", { name: "Enviar primeiro arquivo" })).toBeDefined();
    });
});
