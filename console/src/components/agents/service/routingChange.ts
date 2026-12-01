import { jevWithReasons, type Routing, type RoutingChange } from "../../../api/routing";

function cleaned(reasons: string[]): string[] {
    return reasons.map((reason) => reason.trim()).filter((reason) => reason !== "");
}

export function routingChange(
    saved: Routing,
    draft: Routing,
    currentJev: Record<string, unknown> | undefined,
): RoutingChange {
    const change: RoutingChange = {};
    if (draft["defaultDepartment"] && draft["defaultDepartment"] !== saved["defaultDepartment"]) {
        change.department = draft["defaultDepartment"];
    }
    if (draft["humanHandoff"] !== saved["humanHandoff"]) {
        change.handoff = draft["humanHandoff"];
    }
    if (
        draft["handoffDepartment"] &&
        draft["handoffDepartment"] !== saved["handoffDepartment"]
    ) {
        change.handoff_department = draft["handoffDepartment"];
    }
    if (JSON.stringify(cleaned(draft["reasons"])) !== JSON.stringify(cleaned(saved["reasons"]))) {
        change.jev_json = jevWithReasons(currentJev, cleaned(draft["reasons"]));
    }
    return change;
}
