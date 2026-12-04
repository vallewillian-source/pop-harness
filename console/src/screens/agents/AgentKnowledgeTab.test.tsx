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
        description: `${name} description`,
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
    item("trecho_1", "Opening hours", "Monday to Friday, from 7:30 am to 7:00 pm.", ["agenda"]),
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
            description: "Answers questions and books appointments",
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
        setLocale("en-US");
        stored.groups = [
            group("grupo_1", "Policies and hours", [AGENT]),
            group("grupo_2", "Agreements", [AGENT]),
            group("grupo_3", "Other topics", []),
        ];
    });

    it("shows the summary, the linked groups and the group snippets", async () => {
        build();
        await waitFor(() => {
            expect(screen.getByText("2 linked groups · 1 snippet")).toBeDefined();
        });
        expect(screen.getByText("Search ready")).toBeDefined();
        expect(screen.getByRole("button", { name: "Link existing group" })).toBeDefined();
        expect(screen.getByRole("button", { name: "Add knowledge" })).toBeDefined();
        expect(
            screen.getByRole("button", { name: /Policies and hours/ }),
        ).toBeDefined();
        expect(screen.getByText("1 other group in library")).toBeDefined();
        await waitFor(() => {
            expect(screen.getByText("Opening hours")).toBeDefined();
        });
        expect(
            screen.getByText("Monday to Friday, from 7:30 am to 7:00 pm."),
        ).toBeDefined();
        expect(screen.getByRole("button", { name: "Unlink" })).toBeDefined();
        expect(screen.getByRole("button", { name: "New snippet" })).toBeDefined();
    });

    it("shows the warning when search is out of date", async () => {
        stored.groups = [
            group("grupo_1", "Policies and hours", [AGENT], "pending index"),
        ];
        build();
        await waitFor(() => {
            expect(screen.getByText("Search out of date")).toBeDefined();
        });
        expect(screen.getByText("pending index")).toBeDefined();
    });
});
