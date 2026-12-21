import { useCallback, useEffect, useRef, useState } from "react";
import { request } from "@console/api/client";
import type { InboxConversation } from "@console/api/inbox";
import type { Department } from "@console/api/structure";
import { listStructure } from "@console/api/structure";
import {
    departmentMembers,
    memberLineOwner,
    memberLineOwnerId,
    membersPath,
    peopleFromMembersPage,
    whatsappNumberMap,
    type IntegrationSummary,
    type MemberLineOwner,
    type MembersPage,
    type PersonRecord,
} from "./detailsData";

export function useDepartments(orgId: string): {
    departments: Department[];
    refresh: () => void;
} {
    const [departments, setDepartments] = useState<Department[]>([]);
    const sequence = useRef(0);
    const load = useCallback(() => {
        if (orgId === "") return;
        const current = sequence.current + 1;
        sequence.current = current;
        listStructure("department", orgId)
            .then((items) => {
                if (sequence.current !== current) return;
                setDepartments(items.filter((item) => item.status !== "archived"));
            })
            .catch(() => undefined);
    }, [orgId]);
    useEffect(() => {
        load();
        return () => {
            sequence.current += 1;
        };
    }, [load]);
    return { departments, refresh: load };
}

export function useWhatsappNumbers(orgId: string): Map<string, string> {
    const [numbers, setNumbers] = useState<Map<string, string>>(() => new Map());
    const sequence = useRef(0);
    useEffect(() => {
        if (orgId === "") return;
        const current = sequence.current + 1;
        sequence.current = current;
        request<{ items: IntegrationSummary[] }>(
            `/admin/v1/orgs/${encodeURIComponent(orgId)}/integrations?limit=200`,
        )
            .then((page) => {
                if (sequence.current !== current) return;
                const items = Array.isArray(page?.items) ? page.items : [];
                setNumbers(whatsappNumberMap(items));
            })
            .catch(() => undefined);
        return () => {
            sequence.current += 1;
        };
    }, [orgId]);
    return numbers;
}

export function useMembers(
    orgId: string,
    departmentId: string | null,
    enabled: boolean,
): {
    members: string[];
    refresh: () => void;
} {
    const [members, setMembers] = useState<string[]>([]);
    const sequence = useRef(0);
    const pending = useRef(false);
    const load = useCallback(() => {
        if (!enabled || orgId === "") {
            pending.current = false;
            setMembers([]);
            return;
        }
        const current = sequence.current + 1;
        sequence.current = current;
        pending.current = true;
        request<MembersPage>(membersPath(orgId))
            .then((page) => {
                if (sequence.current !== current) return;
                pending.current = false;
                setMembers(departmentMembers(page, departmentId));
            })
            .catch(() => {
                if (sequence.current !== current) return;
                pending.current = false;
                setMembers([]);
            });
    }, [orgId, departmentId, enabled]);
    useEffect(() => {
        load();
        return () => {
            sequence.current += 1;
            pending.current = false;
        };
    }, [load]);
    const refresh = useCallback(() => {
        if (pending.current) return;
        load();
    }, [load]);
    return { members, refresh };
}

export function useMemberLineOwner(
    orgId: string,
    conversation: InboxConversation | null,
): MemberLineOwner | null {
    const actorId = conversation === null ? null : memberLineOwnerId(conversation);
    const [people, setPeople] = useState<PersonRecord[]>([]);
    useEffect(() => {
        if (orgId === "" || actorId === null) {
            setPeople([]);
            return;
        }
        let active = true;
        const load = async () => {
            const groups: Array<Record<string, unknown>> = [];
            const cursors = new Set<string>();
            let cursor: string | null = null;
            for (;;) {
                const query = new URLSearchParams({ limit: "200" });
                if (cursor !== null) query.set("cursor", cursor);
                const page = await request<MembersPage>(
                    `${membersPath(orgId)}?${query.toString()}`,
                );
                const items = Array.isArray(page?.items) ? page.items : [];
                groups.push(...items);
                const next =
                    typeof page?.next_cursor === "string" && page.next_cursor.trim() !== ""
                        ? page.next_cursor
                        : null;
                if (next === null || cursors.has(next)) break;
                cursors.add(next);
                cursor = next;
            }
            if (active) setPeople(peopleFromMembersPage({ items: groups, next_cursor: null }));
        };
        void load().catch(() => {
            if (active) setPeople([]);
        });
        return () => {
            active = false;
        };
    }, [orgId, actorId]);
    if (conversation === null || actorId === null) return null;
    return memberLineOwner(conversation, people);
}
