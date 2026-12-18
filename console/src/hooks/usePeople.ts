import { useCallback, useEffect, useState } from "react";
import { listOrgPeople } from "../api/people";
import {
    useExtensions,
    type PeopleSource,
    type Person,
} from "../extensions/registry";

const FALLBACK_SOURCE_ID = "org-members";

type PendingLoad = {
    epoch: number;
    promise: Promise<Person[]>;
};

const peopleCache = new Map<string, Person[]>();
const peopleEpochs = new Map<string, number>();
const pendingLoads = new Map<string, PendingLoad>();

function cacheKey(orgId: string, sourceId: string): string {
    return `${sourceId}:${orgId}`;
}

function epochOf(key: string): number {
    return peopleEpochs.get(key) ?? 0;
}

function invalidateKey(key: string): void {
    peopleCache.delete(key);
    pendingLoads.delete(key);
    peopleEpochs.set(key, epochOf(key) + 1);
}

export function clearPeopleCache(): void {
    for (const key of pendingLoads.keys()) {
        peopleEpochs.set(key, epochOf(key) + 1);
    }
    peopleCache.clear();
    pendingLoads.clear();
}

function loadPeople(
    key: string,
    source: PeopleSource | null,
    orgId: string,
): Promise<Person[]> {
    const cached = peopleCache.get(key);
    if (cached !== undefined) return Promise.resolve(cached);
    const epoch = epochOf(key);
    const pending = pendingLoads.get(key);
    if (pending !== undefined && pending.epoch === epoch) return pending.promise;
    const entry: PendingLoad = { epoch, promise: Promise.resolve([]) };
    const promise = Promise.resolve()
        .then(() => (source === null ? listOrgPeople(orgId) : source.load(orgId)))
        .then((people) => {
            if (epochOf(key) === epoch) peopleCache.set(key, people);
            return people;
        })
        .finally(() => {
            if (pendingLoads.get(key) === entry) pendingLoads.delete(key);
        });
    entry.promise = promise;
    pendingLoads.set(key, entry);
    return promise;
}

type Snapshot = {
    key: string | null;
    people: Person[];
    loading: boolean;
    error: Error | null;
};

function errorOf(failure: unknown): Error {
    return failure instanceof Error ? failure : new Error(String(failure));
}

function snapshotForKey(key: string | null): Snapshot {
    if (key === null) return { key: null, people: [], loading: false, error: null };
    const cached = peopleCache.get(key);
    return {
        key,
        people: cached ?? [],
        loading: cached === undefined,
        error: null,
    };
}

export type UsePeopleResult = {
    people: Person[];
    loading: boolean;
    error: Error | null;
    refresh: () => void;
};

export function usePeople(orgId: string | null | undefined): UsePeopleResult {
    const { peopleSources } = useExtensions();
    const source = peopleSources[0] ?? null;
    const normalizedOrgId = orgId?.trim() ?? "";
    const key =
        normalizedOrgId === ""
            ? null
            : cacheKey(normalizedOrgId, source?.id ?? FALLBACK_SOURCE_ID);
    const [revision, setRevision] = useState(0);
    const [snapshot, setSnapshot] = useState<Snapshot>(() => snapshotForKey(key));

    useEffect(() => {
        if (key === null) {
            setSnapshot({ key: null, people: [], loading: false, error: null });
            return;
        }
        const cached = peopleCache.get(key);
        if (cached !== undefined) {
            setSnapshot({ key, people: cached, loading: false, error: null });
            return;
        }
        let active = true;
        setSnapshot({ key, people: [], loading: true, error: null });
        void loadPeople(key, source, normalizedOrgId).then(
            (people) => {
                if (!active) return;
                setSnapshot({ key, people, loading: false, error: null });
            },
            (failure: unknown) => {
                if (!active) return;
                setSnapshot({ key, people: [], loading: false, error: errorOf(failure) });
            },
        );
        return () => {
            active = false;
        };
    }, [key, revision, normalizedOrgId, source]);

    const refresh = useCallback(() => {
        if (key === null) return;
        invalidateKey(key);
        setSnapshot({ key, people: [], loading: true, error: null });
        setRevision((value) => value + 1);
    }, [key]);

    const visible = snapshot.key === key ? snapshot : snapshotForKey(key);
    return {
        people: visible.people,
        loading: visible.loading,
        error: visible.error,
        refresh,
    };
}
