
import { request } from "./client";
import type { Agent } from "./agents";
import { translate } from "../i18n";

export const LIMIT_REASONS = 15;

export const LIMIT_REASON = 300;

export type Routing = {
    "defaultDepartment": string | null;
    "humanHandoff": boolean;
    "handoffDepartment": string | null;
    "reasons": string[];
};

export type RoutingChange = {
    department?: string;
    handoff?: boolean;
    handoff_department?: string;
    jev_json?: string;
};

export function agentRouting(agent: Agent): Routing {
    const raw = agent.jev?.["situacoes_de_handoff"];
    const reasons = Array.isArray(raw)
        ? raw.filter((reason): reason is string => typeof reason === "string")
        : [];
    return {
        "defaultDepartment": agent.default_department_id,
        "humanHandoff": agent.human_handoff_enabled ?? false,
        "handoffDepartment": agent.human_handoff_department_id,
        "reasons": reasons,
    };
}

export function cleanReasons(reasons: string[]): string[] {
    return reasons.map((reason) => reason.trim()).filter((reason) => reason.length > 0);
}

export function validateRouting(value: Routing): Record<string, string> {
    const errors: Record<string, string> = {};
    if (value["humanHandoff"] && !value["handoffDepartment"]) {
        errors["handoffDepartment"] = translate("routing.validationHumanDepartment");
    }
    const cleaned = cleanReasons(value["reasons"]);
    if (cleaned.length > LIMIT_REASONS) {
        errors["reasons"] = translate("routing.validationTooManyReasons", {
            limit: LIMIT_REASONS,
            count: cleaned.length,
        });
    }
    value["reasons"].forEach((reason, index) => {
        if (reason.trim().length > LIMIT_REASON) {
            errors[`reason-${index}`] = translate("routing.validationReasonTooLong", {
                limit: LIMIT_REASON,
            });
        }
    });
    return errors;
}

export function jevWithReasons(jev: Record<string, unknown> | undefined, reasons: string[]): string {
    return JSON.stringify({ ...(jev ?? {}), "situacoes_de_handoff": reasons });
}

export async function saveRouting(
    org: string,
    agent: string,
    version: number,
    change: RoutingChange,
): Promise<Agent> {
    return request<Agent>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}`,
        {
            method: "PATCH",
            headers: { "if-match": String(version) },
            body: JSON.stringify(change),
        },
    );
}
