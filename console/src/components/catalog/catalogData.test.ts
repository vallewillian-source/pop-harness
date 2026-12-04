import { describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import type { Product } from "../../api/products";
import type { Category } from "../../api/structure";
import {
    agentsForCategory,
    buildCategoryRows,
    buildProductRows,
    categoryCounts,
    formatBRL,
    parsePrice,
    planCategoryLink,
    priceInput,
    productCounts,
    productPrice,
    visibleCategories,
    visibleProducts,
} from "./catalogData";

const ORG = "org_1";

function category(id: string, name: string, status = "active"): Category {
    return {
        id,
        org_id: ORG,
        name,
        description: `${name} description`,
        status,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function product(
    id: string,
    name: string,
    categoryId: string,
    status: Product["status"] = "active",
): Product {
    return {
        id,
        org_id: ORG,
        category_id: categoryId,
        name,
        slug: name.toLowerCase().replace(/\s+/g, "-"),
        aliases: ["alias"],
        description: "",
        price_text: "",
        price_cents: 32000,
        unit: "per visit",
        includes: "",
        excludes: "",
        conditions: "",
        tags: [],
        status,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function agent(id: string, name: string, linked: string[]): Agent {
    return {
        id,
        org_id: ORG,
        name,
        slug: id,
        description: "",
        status: "active",
        version: 1,
        created_at: 1,
        updated_at: 1,
        default_department_id: null,
        human_handoff_department_id: null,
        product_category_ids: linked,
    };
}

const visits = category("cat_1", "Consultations");
const exams = category("cat_2", "Exams");
const oldCategory = category("cat_3", "Archived", "archived");

const visitProduct = product("p_1", "Cardiology Consultation", visits.id);
const echoProduct = product("p_2", "Echocardiogram", exams.id, "inactive");
const oldProduct = product("p_3", "Old campaign", exams.id, "archived");

describe("catalog price", () => {
    it("formats cents as reais", () => {
        expect(formatBRL(129000)).toBe("R$ 1.290,00");
        expect(formatBRL(32000)).toBe("R$ 320,00");
        expect(formatBRL(5)).toBe("R$ 0,05");
    });

    it("parses typed prices", () => {
        expect(parsePrice("320,00")).toBe(32000);
        expect(parsePrice("1.290,50")).toBe(129050);
        expect(parsePrice("99")).toBe(9900);
        expect(parsePrice("")).toBe(0);
        expect(parsePrice("abc")).toBeNull();
        expect(parsePrice("12,345")).toBeNull();
    });

    it("round-trips the input mask", () => {
        expect(priceInput(32000)).toBe("320,00");
        expect(priceInput(129050)).toBe("1290,50");
    });

    it("prefers the free-form price when present", () => {
        const custom = { ...visitProduct, price_text: "R$ 320,00 with recheck" };
        expect(productPrice(custom)).toBe("R$ 320,00 with recheck");
        expect(productPrice(visitProduct)).toBe("R$ 320,00");
    });
});

describe("catalog filters", () => {
    const all = [visitProduct, echoProduct, oldProduct];

    it("hides archived products from the essential mode", () => {
        const rows = visibleProducts(
            all,
            [visits, exams, oldCategory],
            { search: "", status: "all", category: "all" },
            false,
        );
        expect(rows.map((row) => row.id)).toEqual([visitProduct.id, echoProduct.id]);
    });

    it("shows archived products in the advanced mode", () => {
        const rows = visibleProducts(
            all,
            [visits, exams, oldCategory],
            { search: "", status: "all", category: "all" },
            true,
        );
        expect(rows).toHaveLength(3);
    });

    it("filters by status, category and alias", () => {
        expect(
            visibleProducts(
                all,
                [visits, exams, oldCategory],
                { search: "", status: "inactive", category: "all" },
                true,
            ).map((row) => row.id),
        ).toEqual([echoProduct.id]);

        expect(
            visibleProducts(
                all,
                [visits, exams, oldCategory],
                { search: "", status: "all", category: visits.id },
                true,
            ).map((row) => row.id),
        ).toEqual([visitProduct.id]);

        expect(
            visibleProducts(
                all,
                [visits, exams, oldCategory],
                { search: "alias", status: "all", category: "all" },
                true,
            ),
        ).toHaveLength(3);
    });

    it("filters categories by name and hides archived in essential", () => {
        const visible = visibleCategories(
            [visits, exams, oldCategory],
            all,
            { search: "exa", status: "all" },
            false,
        );
        expect(visible.map((entry) => entry.id)).toEqual([exams.id]);
    });

    it("counts only the status in the filter for the summary", () => {
        const filtered = visibleProducts(
            all,
            [visits, exams, oldCategory],
            { search: "", status: "all", category: "all" },
            true,
        );
        expect(
            productCounts(all, filtered, {
                search: "",
                status: "active",
                category: "all",
            }),
        ).toEqual({ shown: 3, total: 1, active: true });

        const categories = [visits, exams, oldCategory];
        expect(
            categoryCounts(categories, categories, {
                search: "",
                status: "all",
            }),
        ).toEqual({ shown: 3, total: 3, active: false });
    });
});

describe("catalog links", () => {
    const bia = agent("a_1", "Bia Attendant", []);
    const leo = agent("a_2", "Leo Quotations", ["cat_1", "cat_2"]);

    it("treats an empty list as every category", () => {
        expect(agentsForCategory([bia, leo], "cat_1").map((entry) => entry.id)).toEqual([
            bia.id,
            leo.id,
        ]);
        expect(agentsForCategory([bia, leo], "cat_3").map((entry) => entry.id)).toEqual([
            bia.id,
        ]);
    });

    it("builds rows with the offering agents and product counts", () => {
        const products = buildProductRows([visitProduct, echoProduct], [visits, exams], [bia, leo]);
        expect(products[0]?.agents.map((entry) => entry.id)).toEqual([bia.id, leo.id]);
        expect(products[1]?.agents.map((entry) => entry.id)).toEqual([bia.id, leo.id]);

        const categories = buildCategoryRows([visits], [visitProduct, echoProduct], [bia, leo]);
        expect(categories[0]?.products).toHaveLength(1);
        expect(categories[0]?.explicitAgents).toBe(1);
    });

    it("keeps unrestricted agents untouched when checking", () => {
        expect(planCategoryLink(bia, "cat_1", true, ["cat_1", "cat_2"])).toEqual({
            kind: "keep",
        });
    });

    it("adds the category to a restricted agent", () => {
        expect(planCategoryLink(leo, "cat_3", true, ["cat_1", "cat_2", "cat_3"])).toEqual({
            kind: "change",
            ids: ["cat_1", "cat_2", "cat_3"],
        });
    });

    it("restricts an unrestricted agent when unchecking", () => {
        expect(planCategoryLink(bia, "cat_2", false, ["cat_1", "cat_2"])).toEqual({
            kind: "change",
            ids: ["cat_1"],
        });
    });

    it("blocks when removing the last category would mean every category", () => {
        const only = agent("a_3", "Only Consultations", ["cat_1"]);
        expect(planCategoryLink(only, "cat_1", false, ["cat_1"])).toEqual({
            kind: "blocked",
        });
        expect(planCategoryLink(bia, "cat_1", false, ["cat_1"])).toEqual({
            kind: "blocked",
        });
    });

    it("removes the category from a restricted agent", () => {
        expect(planCategoryLink(leo, "cat_1", false, ["cat_1", "cat_2"])).toEqual({
            kind: "change",
            ids: ["cat_2"],
        });
        expect(planCategoryLink(leo, "cat_2", false, ["cat_1", "cat_2"])).toEqual({
            kind: "change",
            ids: ["cat_1"],
        });
    });
});
