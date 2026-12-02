import { describe, expect, it } from "vitest";
import type { Agente } from "../../api/agents";
import type { KnowledgeGroup, KnowledgeItem } from "../../api/knowledge";
import {
    EMPTY_FILTERS,
    agentInitials,
    agentShortName,
    filterRows,
    libraryStats,
    pendingAgentIds,
    rowWarning,
    shortId,
    statusVisible,
    usageMatches,
    visibleSnippets,
    type KnowledgeRow,
} from "./libraryData";

const ORG = "org-1";

function group(
    id: string,
    name: string,
    agents: string[],
    status = "active",
): KnowledgeGroup {
    return {
        id,
        org_id: ORG,
        name,
        description: `${name} descrição`,
        status,
        version: 2,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        agents,
    };
}

function item(
    id: string,
    title: string,
    content: string,
    position: number,
    groupId: string,
): KnowledgeItem {
    return {
        id,
        org_id: ORG,
        group_id: groupId,
        title,
        content,
        tags: [],
        position,
        status: "active",
        version: 1,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    };
}

function agent(id: string, name: string): Agente {
    return {
        id,
        org_id: ORG,
        name,
        slug: name.toLocaleLowerCase().replace(/\s+/g, "-"),
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

const bia = agent("agent-bia", "Bia Atendente");

function row(
    data: KnowledgeGroup,
    snippets: KnowledgeItem[],
    agents: Agente[] = [],
): KnowledgeRow {
    return {
        group: data,
        items: snippets,
        agents,
        snippets: snippets.length,
        warning: null,
    };
}

const policies = group("group-1", "Políticas e horários", [bia.id]);
const prices = group("group-2", "Convênios e preços", []);
const campaign = group("group-3", "Campanha antiga", [], "archived");

const rows = [
    row(
        policies,
        [
            item("item-1", "Horário de funcionamento", "Aos sábados atendemos das 8h às 12h.", 1, policies.id),
            item("item-2", "Política de cancelamento", "Cancelamentos com 24h de antecedência são gratuitos.", 0, policies.id),
        ],
        [bia],
    ),
    row(
        prices,
        [item("item-3", "Reembolso", "Reembolsos em até sete dias úteis.", 0, prices.id)],
    ),
    row(
        campaign,
        [item("item-4", "Check-up", "Valores promocionais encerrados.", 0, campaign.id)],
    ),
];

describe("libraryData filters", () => {
    it("hides archived groups in the essential mode and shows them in advanced", () => {
        const essential = filterRows(rows, { ...EMPTY_FILTERS, status: "active" }, false);
        const advanced = filterRows(rows, { ...EMPTY_FILTERS, status: "all" }, true);
        expect(essential.map((entry) => entry.group.name)).toEqual([
            "Políticas e horários",
            "Convênios e preços",
        ]);
        expect(advanced.map((entry) => entry.group.name)).toContain("Campanha antiga");
        expect(statusVisible("archived", "all", false)).toBe(false);
        expect(statusVisible("archived", "all", true)).toBe(true);
    });

    it("searches group names and snippet content without accents", () => {
        const byName = filterRows(rows, { ...EMPTY_FILTERS, status: "all", search: "convenios" }, true);
        const byContent = filterRows(rows, { ...EMPTY_FILTERS, status: "all", search: "sabado" }, true);
        expect(byName.map((entry) => entry.group.id)).toEqual(["group-2"]);
        expect(byContent.map((entry) => entry.group.id)).toEqual(["group-1"]);
    });

    it("filters by linked assistant and by groups without usage", () => {
        expect(usageMatches(rows[0]!, bia.id)).toBe(true);
        expect(usageMatches(rows[1]!, "none")).toBe(true);
        const used = filterRows(rows, { ...EMPTY_FILTERS, status: "all", usage: bia.id }, true);
        const unused = filterRows(rows, { ...EMPTY_FILTERS, status: "all", usage: "none" }, true);
        expect(used.map((entry) => entry.group.id)).toEqual(["group-1"]);
        expect(unused.map((entry) => entry.group.id)).toEqual(["group-2", "group-3"]);
    });

    it("filters snippets of the selected group by a second term and keeps order", () => {
        const selected = rows[0]!;
        const all = visibleSnippets(selected, EMPTY_FILTERS);
        expect(all.map((entry) => entry.id)).toEqual(["item-2", "item-1"]);
        const filtered = visibleSnippets(selected, {
            ...EMPTY_FILTERS,
            snippetFilter: "sabado",
        });
        expect(filtered.map((entry) => entry.id)).toEqual(["item-1"]);
    });
});

describe("libraryData helpers", () => {
    it("counts groups and snippets", () => {
        expect(libraryStats(rows)).toEqual({ groups: 3, snippets: 4 });
    });

    it("finds pending index warnings and their linked agents", () => {
        const warned: KnowledgeRow = {
            ...rows[0]!,
            warning: "índice não atualizado",
            group: { ...rows[0]!.group, index_warning: "índice não atualizado" },
        };
        expect(rowWarning(warned)).toBe("índice não atualizado");
        expect(pendingAgentIds([warned, rows[1]!])).toEqual([bia.id]);
        const onlyRowWarning = { ...rows[0]!, warning: "índice pendente" };
        expect(pendingAgentIds([onlyRowWarning])).toEqual([bia.id]);
    });

    it("formats identifiers and assistant names", () => {
        expect(shortId("01a2372b-e54e-735b-98fb-083b8a8f35c7")).toBe("01a2372b");
        expect(agentShortName("Bia Atendente")).toBe("Bia");
        expect(agentInitials("Bia Atendente")).toBe("BA");
        expect(agentInitials("")).toBe("?");
    });
});
