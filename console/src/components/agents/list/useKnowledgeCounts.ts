import { useEffect, useState } from "react";
import { listItems, type KnowledgeGroup } from "../../../api/knowledge";

const UNKNOWN = -1;

const cache = new Map<string, number>();

function cacheKey(orgId: string, groupId: string): string {
    return `${orgId}:${groupId}`;
}

function cachedCounts(orgId: string, groups: KnowledgeGroup[]): Record<string, number> {
    const counts: Record<string, number> = {};
    for (const group of groups) {
        const count = cache.get(cacheKey(orgId, group.id));
        if (count !== undefined) counts[group.id] = count;
    }
    return counts;
}

export function useKnowledgeCounts(
    orgId: string,
    groups: KnowledgeGroup[],
): Record<string, number> {
    const [counts, setCounts] = useState<Record<string, number>>(() =>
        cachedCounts(orgId, groups),
    );

    useEffect(() => {
        const missing = groups.filter((group) => !cache.has(cacheKey(orgId, group.id)));
        setCounts(cachedCounts(orgId, groups));
        if (missing.length === 0) return;
        let alive = true;
        void Promise.all(
            missing.map(async (group) => {
                try {
                    const items = await listItems(orgId, group.id);
                    return [group.id, items.length] as const;
                } catch {
                    return [group.id, UNKNOWN] as const;
                }
            }),
        ).then((pairs) => {
            if (!alive) return;
            for (const [id, count] of pairs) {
                cache.set(cacheKey(orgId, id), count);
            }
            setCounts(cachedCounts(orgId, groups));
        });
        return () => {
            alive = false;
        };
    }, [orgId, groups]);

    return counts;
}
