import type { Person } from "../extensions/registry";
import { request } from "./client";

const MEMBER_PAGE_LIMIT = 200;

const NAME_COLLATOR = new Intl.Collator("en-US", { sensitivity: "base" });

type MemberActor = {
    actor_id?: unknown;
    display_name?: unknown;
};

type MemberGroup = {
    department_id?: unknown;
    actor_ids?: unknown;
    actors?: unknown;
};

type MembersPage = {
    items?: unknown;
    next_cursor?: unknown;
};

export function personNameFallback(actorId: string): string {
    const trimmed = actorId.trim();
    if (!trimmed.startsWith("user:")) return trimmed;
    const short = trimmed.slice("user:".length);
    return short === "" ? trimmed : short;
}

export function comparePeopleByName(left: Person, right: Person): number {
    const byName = NAME_COLLATOR.compare(left.name, right.name);
    if (byName !== 0) return byName;
    return left.actorId < right.actorId ? -1 : left.actorId > right.actorId ? 1 : 0;
}

function normalizeText(value: unknown): string {
    return typeof value === "string" ? value.trim() : "";
}

function membersPagePath(orgId: string, cursor: string | null): string {
    const parameters = new URLSearchParams({ limit: String(MEMBER_PAGE_LIMIT) });
    if (cursor !== null) parameters.set("cursor", cursor);
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/members?${parameters.toString()}`;
}

function nextCursorOf(page: MembersPage | null | undefined): string | null {
    if (page === null || page === undefined) return null;
    const raw = page.next_cursor;
    return typeof raw === "string" && raw.trim() !== "" ? raw : null;
}

export async function listOrgPeople(orgId: string): Promise<Person[]> {
    const org = orgId.trim();
    if (org === "") return [];
    const actorIds: string[] = [];
    const seen = new Set<string>();
    const names = new Map<string, string>();
    const cursors = new Set<string>();
    let cursor: string | null = null;
    for (;;) {
        const page = await request<MembersPage | null>(membersPagePath(org, cursor));
        const items =
            page !== null && page !== undefined && Array.isArray(page.items) ? page.items : [];
        for (const item of items) {
            if (item === null || typeof item !== "object") continue;
            const group = item as MemberGroup;
            if (Array.isArray(group.actors)) {
                for (const entry of group.actors) {
                    if (entry === null || typeof entry !== "object") continue;
                    const actor = entry as MemberActor;
                    const actorId = normalizeText(actor.actor_id);
                    const displayName = normalizeText(actor.display_name);
                    if (actorId !== "" && displayName !== "" && !names.has(actorId)) {
                        names.set(actorId, displayName);
                    }
                }
            }
            if (!Array.isArray(group.actor_ids)) continue;
            for (const rawActor of group.actor_ids) {
                const actorId = normalizeText(rawActor);
                if (actorId === "" || seen.has(actorId)) continue;
                seen.add(actorId);
                actorIds.push(actorId);
            }
        }
        const next = nextCursorOf(page);
        if (next === null || cursors.has(next)) break;
        cursors.add(next);
        cursor = next;
    }
    return actorIds
        .map((actorId) => ({
            actorId,
            name: names.get(actorId) ?? personNameFallback(actorId),
        }))
        .sort(comparePeopleByName);
}
