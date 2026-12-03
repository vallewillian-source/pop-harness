import { beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import {
    AgentWorkspaceProvider,
    type AgentWorkspaceValue,
} from "../../components/agents/agentData";
import { setLocale } from "../../i18n";
import type { KnowledgeGroup, KnowledgeItem } from "../../api/knowledge";
import { AgentKnowledgeTab } from "./AgentKnowledgeTab";

const ORG = "org_1";
const AGENT = "ag_1";

function group(id: string, name: string, agents: string[], warning: string | null = null): KnowledgeGroup {
    return {
        id,
        org_id: ORG,
        name,
        description: `${name} descrição`,
        status: "active",
        version: 3,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        agents,
        index_warning: warning,
    };
}

function item(id: string, title: string, content: string, tags: string[]): KnowledgeItem {
    return {
        id,
        org_id: ORG,
        group_id: "grupo_1",
        title,
        content,
        tags,
        position: 0,
        status: "active",
        version: 1,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        index_warning: null,
    };
}

const ITEMS = [
    item("trecho_1", "Horário de funcionamento", "Segunda a sexta, das 7h30 às 19h00.", ["agenda"]),
];

const stored = vi.hoisted(() => ({
    groups: [] as KnowledgeGroup[],
}));

vi.mock("../../api/knowledge", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/knowledge")>();
    return {
        ...actual,
        listGroups: vi.fn(async () =>
            stored.groups.map(({ agents, ...rest }) => rest),
        ),
        getGroup: vi.fn(async (_org: string, id: string) =>
            stored.groups.find((entry) => entry.id === id),
        ),
        listItems: vi.fn(async (_org: string, id: string) =>
            id === "grupo_1" ? ITEMS : [],
        ),
    };
});

function workspace(groups: KnowledgeGroup[], replaceGroups: (next: KnowledgeGroup[]) => void): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT,
        org: null,
        agent: {
            id: AGENT,
            org_id: ORG,
            name: "Bia Atendente",
            slug: "bia-atendente",
            description: "Atende dúvidas e agenda",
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
        groups,
        files: [],
        tests: [],
        departments: [],
        loading: false,
        error: null,
        reload: () => undefined,
        replaceAgent: () => undefined,
        replaceInstructions: () => undefined,
        replaceIntegrations: () => undefined,
        replaceGroups,
        replaceFiles: () => undefined,
        replaceTests: () => undefined,
        refreshFiles: async () => undefined,
        refreshGroups: async () => undefined,
        refreshTests: async () => undefined,
    };
}

function Harness() {
    const [groups, setGroups] = useState<KnowledgeGroup[]>([]);
    return (
        <AgentWorkspaceProvider value={workspace(groups, setGroups)}>
            <AgentKnowledgeTab />
        </AgentWorkspaceProvider>
    );
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/knowledge-base`]}>
            <ConsoleModeProvider>
                <Harness />
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

describe("AgentKnowledgeTab", () => {
    beforeEach(() => {
        setLocale("pt-BR");
        stored.groups = [
            group("grupo_1", "Políticas e horários", [AGENT]),
            group("grupo_2", "Convênios", [AGENT]),
            group("grupo_3", "Outros assuntos", []),
        ];
    });

    it("mostra o resumo, os grupos vinculados e os trechos do grupo", async () => {
        build();
        await waitFor(() => {
            expect(screen.getByText("2 grupos vinculados · 1 trecho")).toBeDefined();
        });
        expect(screen.getByText("Busca pronta")).toBeDefined();
        expect(screen.getByRole("button", { name: "Vincular grupo" })).toBeDefined();
        expect(screen.getByRole("button", { name: "Adicionar conhecimento" })).toBeDefined();
        expect(
            screen.getByRole("button", { name: /Políticas e horários/ }),
        ).toBeDefined();
        expect(screen.getByText("1 outro grupo na biblioteca")).toBeDefined();
        await waitFor(() => {
            expect(screen.getByText("Horário de funcionamento")).toBeDefined();
        });
        expect(
            screen.getByText("Segunda a sexta, das 7h30 às 19h00."),
        ).toBeDefined();
        expect(screen.getByRole("button", { name: "Desvincular" })).toBeDefined();
        expect(screen.getByRole("button", { name: "Novo trecho" })).toBeDefined();
    });

    it("mostra o aviso quando a busca está desatualizada", async () => {
        stored.groups = [
            group("grupo_1", "Políticas e horários", [AGENT], "índice pendente"),
        ];
        build();
        await waitFor(() => {
            expect(screen.getByText("Busca desatualizada")).toBeDefined();
        });
        expect(screen.getByText("índice pendente")).toBeDefined();
    });
});
