import { describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import type { KnowledgeGroup, KnowledgeItem } from "../../api/knowledge";
import {
    EMPTY_FILTERS,
    agentInitials,
    agentShortName,
    filterRows,
    knowledgeItemKind,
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
        description: `${name} description`,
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

function agent(id: string, name: string): Agent {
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
    agents: Agent[] = [],
): KnowledgeRow {
    return {
        group: data,
        items: snippets,
        agents,
        snippets: snippets.length,
        warning: null,
    };
}

const policies = group("group-1", "Policies and hours", [bia.id]);
const prices = group("group-2", "Agreements and prices", []);
const campaign = group("group-3", "Old campaign", [], "archived");

const rows = [
    row(
        policies,
        [
            item("item-1", "Opening hours", "On Saturdays we answer from 8 am to noon.", 1, policies.id),
            item("item-2", "Cancellation policy", "Cancellations 24 hours in advance are free.", 0, policies.id),
        ],
        [bia],
    ),
    row(
        prices,
        [item("item-3", "Refund", "Refunds within seven business days.", 0, prices.id)],
    ),
    row(
        campaign,
        [item("item-4", "Check-up", "Promotional prices closed.", 0, campaign.id)],
    ),
];

describe("libraryData filters", () => {
    it("hides archived groups in the essential mode and shows them in advanced", () => {
        const essential = filterRows(rows, { ...EMPTY_FILTERS, status: "active" }, false);
        const advanced = filterRows(rows, { ...EMPTY_FILTERS, status: "all" }, true);
        expect(essential.map((entry) => entry.group.name)).toEqual([
            "Policies and hours",
            "Agreements and prices",
        ]);
        expect(advanced.map((entry) => entry.group.name)).toContain("Old campaign");
        expect(statusVisible("archived", "all", false)).toBe(false);
        expect(statusVisible("archived", "all", true)).toBe(true);
    });

    it("searches group names and snippet content without accents", () => {
        const byName = filterRows(rows, { ...EMPTY_FILTERS, status: "all", search: "agreements" }, true);
        const byContent = filterRows(rows, { ...EMPTY_FILTERS, status: "all", search: "saturday" }, true);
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
            snippetFilter: "saturday",
        });
        expect(filtered.map((entry) => entry.id)).toEqual(["item-1"]);
    });
});

describe("knowledgeItemKind", () => {
    const kind = (title: string, content = "Plain text content.") =>
        knowledgeItemKind({ title, content });

    it("reads the kind from a known title extension, ignoring case", () => {
        expect(kind("Price list.pdf")).toBe("pdf");
        expect(kind("Guide.PDF")).toBe("pdf");
        expect(kind("notes.md")).toBe("markdown");
        expect(kind("readme.txt")).toBe("text");
        expect(kind("photo.png")).toBe("image");
        expect(kind("scan.jpeg")).toBe("image");
        expect(kind("budget.xlsx")).toBe("sheet");
        expect(kind("data.csv")).toBe("sheet");
        expect(kind("contract.docx")).toBe("document");
        expect(kind("slides.pptx")).toBe("document");
    });

    it("reads a link title as a link", () => {
        expect(kind("https://example.com/help")).toBe("link");
        expect(kind("www.example.com/help")).toBe("link");
    });

    it("reads a markdown heading in the content as markdown", () => {
        expect(kind("Opening hours", "# Hours\nMonday to Friday.")).toBe("markdown");
        expect(kind("Opening hours", "\n\n## Hours\nMonday to Friday.")).toBe("markdown");
    });

    it("falls back to the generic snippet kind without a known signal", () => {
        expect(kind("Opening hours")).toBe("snippet");
        expect(kind("archive.zip")).toBe("snippet");
        expect(kind("Prices 2024. Final version")).toBe("snippet");
        expect(kind("Draft.")).toBe("snippet");
    });
});

describe("libraryData helpers", () => {
    it("counts groups and snippets", () => {
        expect(libraryStats(rows)).toEqual({ groups: 3, snippets: 4 });
    });

    it("finds pending index warnings and their linked agents", () => {
        const warned: KnowledgeRow = {
            ...rows[0]!,
            warning: "index not updated",
            group: { ...rows[0]!.group, index_warning: "index not updated" },
        };
        expect(rowWarning(warned)).toBe("index not updated");
        expect(pendingAgentIds([warned, rows[1]!])).toEqual([bia.id]);
        const onlyRowWarning = { ...rows[0]!, warning: "index pending" };
        expect(pendingAgentIds([onlyRowWarning])).toEqual([bia.id]);
    });

    it("formats identifiers and assistant names", () => {
        expect(shortId("01a2372b-e54e-735b-98fb-083b8a8f35c7")).toBe("01a2372b");
        expect(agentShortName("Bia Attendant")).toBe("Bia");
        expect(agentInitials("Bia Attendant")).toBe("BA");
        expect(agentInitials("")).toBe("?");
    });
});
