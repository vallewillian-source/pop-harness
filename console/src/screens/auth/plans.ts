// Plan and billing cycle carried from the marketing site (?plano=&ciclo=)
// into the signup form. Unknown values fall back to the entry plan on the
// monthly cycle, so a forged parameter never invents a plan, a price, or a
// cycle the visitor did not pick on the site.
export type SitePlan = "inicial" | "expansao" | "operacoes";
export type BillingCycle = "mensal" | "anual";

export interface SignupPlanSelection {
    plan: SitePlan;
    cycle: BillingCycle;
    /** Plan key accepted by pop-auth (matches the plan names in the Terms). */
    planKey: string;
    /** Billing cycle accepted by pop-auth. */
    billingCycle: string;
}

const PLAN_KEYS: Record<SitePlan, string> = {
    inicial: "starter",
    expansao: "growth",
    operacoes: "operations",
};

/** Where "change plan" sends the visitor back to on the marketing site. */
export const SITE_PLANS_URL = "https://popatende.com.br/#planos";

function paramsOf(search: string | URLSearchParams): URLSearchParams {
    return typeof search === "string" ? new URLSearchParams(search) : search;
}

export function signupPlanFromSearch(search: string | URLSearchParams): SignupPlanSelection {
    const params = paramsOf(search);
    const rawPlan = params.get("plano")?.trim().toLowerCase();
    const plan: SitePlan =
        rawPlan === "expansao" || rawPlan === "operacoes" ? rawPlan : "inicial";
    const rawCycle = params.get("ciclo")?.trim().toLowerCase();
    const cycle: BillingCycle = rawCycle === "anual" ? "anual" : "mensal";
    return {
        plan,
        cycle,
        planKey: PLAN_KEYS[plan],
        billingCycle: cycle === "anual" ? "annual" : "monthly",
    };
}

/** Normalized ?plano=&ciclo= for carrying the selection across screens. */
export function signupPlanSearch(search: string | URLSearchParams): string {
    const params = paramsOf(search);
    if (!params.has("plano") && !params.has("ciclo")) return "";
    const selection = signupPlanFromSearch(params);
    return `?plano=${selection.plan}&ciclo=${selection.cycle}`;
}

export function signupPathFromSearch(search: string | URLSearchParams): string {
    return `/signup${signupPlanSearch(search)}`;
}
