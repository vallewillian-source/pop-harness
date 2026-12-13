import { describe, expect, it } from "vitest";
import { signupPathFromSearch, signupPlanFromSearch, signupPlanSearch } from "./plans";

describe("signupPlanFromSearch", () => {
    it("defaults to the entry plan on the monthly cycle without parameters", () => {
        expect(signupPlanFromSearch("")).toEqual({
            plan: "inicial",
            cycle: "mensal",
            planKey: "starter",
            billingCycle: "monthly",
        });
        expect(signupPlanFromSearch("?origem=site_hero")).toEqual(signupPlanFromSearch(""));
    });

    it("keeps the plan and cycle chosen on the site", () => {
        expect(signupPlanFromSearch("?plano=expansao&ciclo=anual")).toEqual({
            plan: "expansao",
            cycle: "anual",
            planKey: "growth",
            billingCycle: "annual",
        });
        expect(signupPlanFromSearch("?plano=operacoes&ciclo=mensal").planKey).toBe("operations");
    });

    it("normalizes case and whitespace on the values", () => {
        const selection = signupPlanFromSearch("?plano=%20Expansao%20&ciclo=ANUAL");
        expect(selection.plan).toBe("expansao");
        expect(selection.cycle).toBe("anual");
    });

    it("falls back to the entry plan and monthly cycle on unknown values", () => {
        const selection = signupPlanFromSearch("?plano=enterprise&ciclo=semestral");
        expect(selection.plan).toBe("inicial");
        expect(selection.cycle).toBe("mensal");
        expect(selection.planKey).toBe("starter");
        expect(selection.billingCycle).toBe("monthly");
    });
});

describe("signupPlanSearch", () => {
    it("is empty when the visit carries no plan or cycle", () => {
        expect(signupPlanSearch("")).toBe("");
        expect(signupPlanSearch("?origem=site_nav")).toBe("");
    });

    it("carries the normalized selection to the next screen", () => {
        expect(signupPlanSearch("?plano=operacoes&ciclo=anual")).toBe("?plano=operacoes&ciclo=anual");
        expect(signupPlanSearch("?ciclo=anual")).toBe("?plano=inicial&ciclo=anual");
        expect(signupPathFromSearch("?plano=expansao")).toBe("/signup?plano=expansao&ciclo=mensal");
    });
});
