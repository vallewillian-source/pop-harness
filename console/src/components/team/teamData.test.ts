import { describe, expect, it } from "vitest";
import type { Agente } from "../../api/agents";
import type { Departamento } from "../../api/structure";
import {
    buildDepartmentRows,
    departmentAgents,
    departmentCounts,
    departmentMatchesSearch,
    departmentRoles,
    emptyTeamFilters,
    normalize,
    shortId,
    sortDepartments,
    statusLabelKey,
    statusTone,
    visibleDepartments,
} from "./teamData";

function department(partial: Partial<Departamento> & { id: string; name: string }): Departamento {
    return {
        org_id: "org_1",
        description: "",
        status: "active",
        version: 1,
        created_at: 0,
        updated_at: 0,
        ...partial,
    };
}

function agent(partial: Partial<Agente> & { id: string; name: string }): Agente {
    return {
        org_id: "org_1",
        slug: partial.name.toLowerCase().replace(/\s+/g, "-"),
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 0,
        updated_at: 0,
        ...partial,
    } as Agente;
}

const RECEPTION = department({ id: "dep_rec", name: "Recepção", description: "Primeiro contato" });
const SALES = department({ id: "dep_sales", name: "Comercial", description: "Orçamentos" });
const BILLING = department({ id: "dep_bill", name: "Financeiro", status: "inactive" });
const OLD = department({ id: "dep_old", name: "Antigo", status: "archived" });

const BIA = agent({
    id: "agt_bia",
    name: "Bia Atendente",
    default_department_id: "dep_rec",
    human_handoff_department_id: "dep_rec",
});
const LEO = agent({
    id: "agt_leo",
    name: "Léo Orçamentos",
    default_department_id: "dep_sales",
    human_handoff_department_id: "dep_rec",
});

describe("team helpers", () => {
    it("normalizes accents and case for search", () => {
        expect(normalize("Recepção")).toBe("recepcao");
    });

    it("shortens long ids only", () => {
        expect(shortId("dep_1")).toBe("dep_1");
        expect(shortId("01a22f2c-7e27-707f-a2f0-fbc83534daf8")).toBe(
            "01a22f2c…daf8",
        );
    });

    it("maps status to label and tone", () => {
        expect(statusLabelKey("active")).toBe("team.statusActive");
        expect(statusLabelKey("inactive")).toBe("team.statusInactive");
        expect(statusLabelKey("archived")).toBe("team.statusArchived");
        expect(statusTone("active")).toBe("success");
        expect(statusTone("inactive")).toBe("muted");
    });

    it("defaults the filter to active in essential and all in advanced", () => {
        expect(emptyTeamFilters(false)).toEqual({ search: "", status: "active" });
        expect(emptyTeamFilters(true)).toEqual({ search: "", status: "all" });
    });
});

describe("department relationships", () => {
    it("detects default and handoff roles", () => {
        expect(departmentRoles(LEO, RECEPTION.id)).toEqual({
            isDefault: false,
            isHandoff: true,
        });
        expect(departmentRoles(BIA, RECEPTION.id)).toEqual({
            isDefault: true,
            isHandoff: true,
        });
        expect(departmentRoles(BIA, SALES.id)).toEqual({
            isDefault: false,
            isHandoff: false,
        });
    });

    it("lists agents using a department in either role", () => {
        expect(departmentAgents([BIA, LEO], RECEPTION.id).map((item) => item.name)).toEqual(
            ["Bia Atendente", "Léo Orçamentos"],
        );
        expect(departmentAgents([BIA, LEO], SALES.id).map((item) => item.name)).toEqual([
            "Léo Orçamentos",
        ]);
    });

    it("builds rows with both role lists", () => {
        const rows = buildDepartmentRows([RECEPTION, SALES], [BIA, LEO]);
        expect(rows[0]?.agents).toHaveLength(2);
        expect(rows[0]?.defaultAgents.map((item) => item.name)).toEqual(["Bia Atendente"]);
        expect(rows[0]?.handoffAgents.map((item) => item.name)).toEqual([
            "Bia Atendente",
            "Léo Orçamentos",
        ]);
        expect(rows[1]?.defaultAgents.map((item) => item.name)).toEqual([
            "Léo Orçamentos",
        ]);
    });

    it("keeps rows usable when agents failed to load", () => {
        const rows = buildDepartmentRows([RECEPTION], null);
        expect(rows[0]?.agents).toEqual([]);
        expect(rows[0]?.defaultAgents).toEqual([]);
    });
});

describe("search and filtering", () => {
    it("matches name, description and the assistants using the department", () => {
        expect(departmentMatchesSearch(RECEPTION, [], "recepcao")).toBe(true);
        expect(departmentMatchesSearch(RECEPTION, [], "primeiro")).toBe(true);
        expect(departmentMatchesSearch(SALES, [LEO], "leo")).toBe(true);
        expect(departmentMatchesSearch(SALES, [], "leo")).toBe(false);
    });

    it("hides archived departments outside advanced mode", () => {
        const filters = emptyTeamFilters(true);
        const essential = visibleDepartments(
            [RECEPTION, SALES, BILLING, OLD],
            null,
            filters,
            false,
        );
        expect(essential.map((item) => item.name)).toEqual([
            "Comercial",
            "Recepção",
            "Financeiro",
        ]);

        const advanced = visibleDepartments(
            [RECEPTION, SALES, BILLING, OLD],
            null,
            filters,
            true,
        );
        expect(advanced.map((item) => item.name)).toEqual([
            "Comercial",
            "Recepção",
            "Financeiro",
            "Antigo",
        ]);
    });

    it("filters by status", () => {
        const active = visibleDepartments(
            [RECEPTION, BILLING, OLD],
            null,
            { search: "", status: "active" },
            true,
        );
        expect(active.map((item) => item.name)).toEqual(["Recepção"]);
    });

    it("sorts active first and then by name", () => {
        expect(sortDepartments([OLD, BILLING, SALES, RECEPTION]).map((item) => item.name)).toEqual(
            ["Comercial", "Recepção", "Financeiro", "Antigo"],
        );
    });

    it("counts shown and total under the active filter", () => {
        const filtered = visibleDepartments(
            [RECEPTION, SALES, BILLING],
            null,
            { search: "", status: "active" },
            true,
        );
        expect(departmentCounts([RECEPTION, SALES, BILLING], filtered, {
            search: "",
            status: "active",
        })).toEqual({ shown: 2, total: 2, active: true });
    });
});
