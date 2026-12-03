import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { setLocale } from "../../i18n";
import type { Agente } from "../../api/agents";
import type { KnowledgeGroup, KnowledgeItem } from "../../api/knowledge";
import { EMPTY_FILTERS, type KnowledgeRow } from "./libraryData";
import { GroupDetail, type GroupDetailActions } from "./GroupDetail";

const ORG = "org-1";

const agent: Agente = {
    id: "agent-bia",
    org_id: ORG,
    name: "Bia Atendente",
    slug: "bia-atendente",
    description: "Atende dúvidas e agenda",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
};

const group: KnowledgeGroup = {
    id: "group-1",
    org_id: ORG,
    name: "Políticas e horários",
    description: "Horários, cancelamento e reembolso.",
    status: "active",
    version: 3,
    created_at: 1_700_000_000,
    updated_at: 1_700_000_000,
    agents: [agent.id],
};

function snippet(id: string, title: string, position: number): KnowledgeItem {
    return {
        id,
        org_id: ORG,
        group_id: group.id,
        title,
        content: "Texto que o assistente consulta antes de responder.",
        tags: ["agenda"],
        position,
        status: "active",
        version: 2,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    };
}

function actions(): GroupDetailActions {
    return {
        editGroup: vi.fn(),
        newSnippet: vi.fn(),
        manageLinks: vi.fn(),
        editSnippet: vi.fn(),
        deleteSnippet: vi.fn(),
        reindexGroup: vi.fn(),
        copyId: vi.fn(),
        archiveGroup: vi.fn(),
        deleteGroup: vi.fn(),
    };
}

function row(items: KnowledgeItem[]): KnowledgeRow {
    return {
        group,
        items,
        agents: [agent],
        snippets: items.length,
        warning: null,
    };
}

afterEach(() => {
    setLocale("pt-BR");
});

describe("GroupDetail", () => {
    it("renders the group, its linked assistant and the snippets in order", () => {
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("item-2", "Cancelamento", 1), snippet("item-1", "Horário", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        expect(screen.getByRole("heading", { name: "Políticas e horários" })).toBeInTheDocument();
        expect(screen.getByText("Mostrando 2 de 2 trechos")).toBeInTheDocument();
        expect(screen.getByRole("link", { name: /Bia/ })).toHaveAttribute(
            "href",
            "/orgs/org-1/agents/agent-bia/knowledge-base",
        );
        const titles = screen.getAllByRole("heading", { level: 3 }).map((node) => node.textContent);
        expect(titles).toEqual(["Horário", "Cancelamento"]);
    });

    it("sends edit and delete intents for a snippet", async () => {
        const handlers = actions();
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("item-1", "Horário", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced
                    actions={handlers}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        await userEvent.click(
            screen.getByRole("button", { name: "Editar trecho Horário" }),
        );
        await userEvent.click(
            screen.getByRole("button", { name: "Excluir trecho Horário" }),
        );
        expect(handlers.editSnippet).toHaveBeenCalledWith("item-1");
        expect(handlers.deleteSnippet).toHaveBeenCalledWith("item-1");
    });

    it("explains an empty group and offers the first snippet", async () => {
        const handlers = actions();
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={handlers}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        expect(screen.getByText("Este grupo está vazio")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Criar primeiro trecho" }));
        expect(handlers.newSnippet).toHaveBeenCalled();
    });

    it("keeps technical identifiers out of the essential header", () => {
        const { rerender } = render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("01a2372b-e54e", "Horário", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );
        expect(screen.queryByText(/01a2372b/)).not.toBeInTheDocument();

        rerender(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("01a2372b-e54e", "Horário", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );
        expect(screen.getAllByText(/01a2372b/).length).toBeGreaterThan(0);
    });
});
