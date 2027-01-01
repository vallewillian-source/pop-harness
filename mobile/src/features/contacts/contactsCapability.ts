import { useEffect, useState } from "react";
import { request } from "@console/api/client";

type CapabilitiesResponse = {
    contacts?: { available?: unknown } | null;
    active_contact?: { available?: unknown } | null;
};

type CapabilitiesSnapshot = {
    contacts: boolean;
    activeContact: boolean;
};

const cache = new Map<string, CapabilitiesSnapshot>();
const inflight = new Map<string, Promise<CapabilitiesSnapshot>>();

function availableFlag(capability: unknown): boolean {
    if (typeof capability !== "object" || capability === null) return false;
    return (capability as { available?: unknown }).available === true;
}

export function parseContactsAvailable(body: unknown): boolean {
    if (typeof body !== "object" || body === null) return false;
    return availableFlag((body as CapabilitiesResponse).contacts);
}

export function parseActiveContactAvailable(body: unknown): boolean {
    if (typeof body !== "object" || body === null) return false;
    return availableFlag((body as CapabilitiesResponse).active_contact);
}

function parseCapabilities(body: unknown): CapabilitiesSnapshot {
    return {
        contacts: parseContactsAvailable(body),
        activeContact: parseActiveContactAvailable(body),
    };
}

function loadCapabilities(orgId: string): Promise<CapabilitiesSnapshot> {
    if (orgId.trim() === "") {
        return Promise.resolve({ contacts: false, activeContact: false });
    }
    const cached = cache.get(orgId);
    if (cached !== undefined) return Promise.resolve(cached);
    const pending = inflight.get(orgId);
    if (pending !== undefined) return pending;
    const task = request<CapabilitiesResponse>(
        `/admin/v1/orgs/${encodeURIComponent(orgId)}/capabilities`,
    )
        .then((body) => {
            const snapshot = parseCapabilities(body);
            cache.set(orgId, snapshot);
            return snapshot;
        })
        .catch(() => {
            const snapshot: CapabilitiesSnapshot = { contacts: false, activeContact: false };
            cache.set(orgId, snapshot);
            return snapshot;
        })
        .finally(() => {
            if (inflight.get(orgId) === task) inflight.delete(orgId);
        });
    inflight.set(orgId, task);
    return task;
}

export async function fetchContactsAvailable(orgId: string): Promise<boolean> {
    return (await loadCapabilities(orgId)).contacts;
}

export async function fetchActiveContactAvailable(orgId: string): Promise<boolean> {
    return (await loadCapabilities(orgId)).activeContact;
}

export function resetContactsCapabilityCache(): void {
    cache.clear();
    inflight.clear();
}

function useCapability(
    orgId: string,
    enabled: boolean,
    pick: (snapshot: CapabilitiesSnapshot) => boolean,
): boolean {
    const [available, setAvailable] = useState(() => {
        if (!enabled || orgId === "") return false;
        const cached = cache.get(orgId);
        return cached === undefined ? false : pick(cached);
    });
    useEffect(() => {
        if (!enabled || orgId === "") {
            setAvailable(false);
            return;
        }
        const cached = cache.get(orgId);
        if (cached !== undefined) {
            setAvailable(pick(cached));
            return;
        }
        let alive = true;
        setAvailable(false);
        void loadCapabilities(orgId).then((snapshot) => {
            if (alive) setAvailable(pick(snapshot));
        });
        return () => {
            alive = false;
        };
    }, [orgId, enabled]);
    return available;
}

export function useContactsCapability(orgId: string): boolean {
    return useCapability(orgId, true, (snapshot) => snapshot.contacts);
}

export function useActiveContactCapability(orgId: string, enabled = true): boolean {
    return useCapability(orgId, enabled, (snapshot) => snapshot.activeContact);
}
