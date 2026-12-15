export type SitePlan = "inicial" | "expansao" | "operacoes";
export type BillingCycle = "mensal" | "anual";

export interface SignupPlanSelection {
    plan: SitePlan;
    cycle: BillingCycle;
    planKey: string;
    billingCycle: string;
}

const PLAN_KEYS: Record<SitePlan, string> = {
    inicial: "starter",
    expansao: "growth",
    operacoes: "operations",
};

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

export function signupPlanSearch(search: string | URLSearchParams): string {
    const params = paramsOf(search);
    if (!params.has("plano") && !params.has("ciclo")) return "";
    const selection = signupPlanFromSearch(params);
    return `?plano=${selection.plan}&ciclo=${selection.cycle}`;
}

export function signupPathFromSearch(search: string | URLSearchParams): string {
    return `/signup${signupPlanSearch(search)}`;
}
