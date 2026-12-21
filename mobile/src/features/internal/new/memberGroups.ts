import { actorLabel, type InternalNames } from "@console/components/internal/internalData";

export type MemberGroup = {
    departmentId: string | null;
    departmentName: string;
    actors: string[];
};

export function groupMembersByDepartment(
    actorIds: readonly string[],
    memberDepartments: Record<string, string>,
    departmentNames: Record<string, string>,
): MemberGroup[] {
    const groups: MemberGroup[] = [];
    const byKey = new Map<string, MemberGroup>();
    for (const actorId of actorIds) {
        const departmentId = memberDepartments[actorId] ?? null;
        const key = departmentId ?? "";
        let group = byKey.get(key);
        if (group === undefined) {
            group = {
                departmentId,
                departmentName:
                    departmentId === null ? "" : (departmentNames[departmentId] ?? ""),
                actors: [],
            };
            byKey.set(key, group);
            groups.push(group);
        }
        group.actors.push(actorId);
    }
    return groups;
}

export function filterMemberCandidates(
    actorIds: readonly string[],
    names: InternalNames,
    query: string,
    memberDepartments: Record<string, string>,
    departmentNames: Record<string, string>,
): string[] {
    const needle = query.trim().toLowerCase();
    if (needle === "") return [...actorIds];
    return actorIds.filter((actorId) => {
        const label = actorLabel(actorId, names).toLowerCase();
        if (label.includes(needle) || actorId.toLowerCase().includes(needle)) return true;
        const departmentId = memberDepartments[actorId];
        if (departmentId === undefined) return false;
        const departmentName = departmentNames[departmentId] ?? "";
        return departmentName.toLowerCase().includes(needle);
    });
}
