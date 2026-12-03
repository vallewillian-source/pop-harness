import type { SofaStatusTone } from "@sofacoding/sofa-ui";

export type GroupStatusKey =
    | "library.groupStatusActive"
    | "library.groupStatusInactive"
    | "library.groupStatusArchived";

export function groupStatusKey(status: string): GroupStatusKey {
    if (status === "inactive") return "library.groupStatusInactive";
    if (status === "archived") return "library.groupStatusArchived";
    return "library.groupStatusActive";
}

export function groupStatusTone(status: string): SofaStatusTone {
    if (status === "active") return "success";
    if (status === "archived") return "muted";
    return "muted";
}
