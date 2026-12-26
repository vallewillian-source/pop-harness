import { useEffect, useState } from "react";
import { request } from "@console/api/client";

type CapabilitiesResponse = {
    contacts?: { available?: unknown } | null;
};

const cache = new Map<string, boolean>();
const inflight = new Map<string, Promise<boolean>>();

export function parseContactsAvailable(body: unknown): boolean {
    if (typeof body !== "object" || body === null) return false;
    const contacts = (body as CapabilitiesResponse).contacts;
    if (typeof contacts !== "object" || contacts === null) return false;
    return contacts.available === true;
}

export async function fetchContactsAvailable(orgId: string): Promise<boolean> {
    if (orgId.trim() === "") return false;
    const cached = cache.get(orgId);
    if (cached !== undefined) return cached;
    const pending = inflight.get(orgId);
    if (pending !== undefined) return pending;
    const task = request<CapabilitiesResponse>(
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/capabilities`,
    )
        .then((body) => {
            const available = parseContactsAvailable(body);
            cache.set(orgId, available);
            return available;
        })
        .catch(() => {
            cache.set(orgId, false);
            return false;
        })
        .finally(() => {
            if (inflight.get(orgId) === task) inflight.delete(orgId);
        });
    inflight.set(orgId, task);
    return task;
}

export function resetContactsCapabilityCache(): void {
    cache.clear();
    inflight.clear();
}

export function useContactsCapability(orgId: string): boolean {
    const [available, setAvailable] = useState(() =>
        orgId === "" ? false : (cache.get(orgId) ?? false),
    );
    useEffect(() => {
        if (orgId === "") {
            setAvailable(false);
            return;
        }
        const cached = cache.get(orgId);
        if (cached !== undefined) {
            setAvailable(cached);
            return;
        }
        let alive = true;
        setAvailable(false);
        void fetchContactsAvailable(orgId).then((value) => {
            if (alive) setAvailable(value);
        });
        return () => {
            alive = false;
        };
    }, [orgId]);
    return available;
}
