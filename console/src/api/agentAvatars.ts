import { useLayoutEffect, useState } from "react";
import { normalizeAvatarVersion, parseAvatarMaxAge } from "./avatars";
import { requestBytes } from "./client";
import { platform } from "../platform";

export type AgentAvatarRequest = {
    orgId: string;
    agentId: string;
    version: string | null | undefined;
};

export type AgentAvatarSource = {
    url: string;
    expiresAt: number;
};

export type AgentAvatarCacheEvent =
    | { type: "clear" }
    | { type: "evict"; url: string }
    | { type: "invalidate"; orgId: string; agentId: string };

export const AGENT_AVATAR_MAX_CONCURRENCY = 4;
export const AGENT_AVATAR_CACHE_LIMIT = 200;
export const AGENT_AVATAR_FAILURE_TTL_MS = 5 * 60_000;

type CacheEntry = {
    url: string | null;
    bytes: Uint8Array;
    mimeType: string;
    etag: string | null;
    expiresAt: number;
};

type QueueItem = {
    start: () => void;
    cancel: () => void;
};

type InflightEntry = {
    promise: Promise<AgentAvatarSource | null>;
    cancel: () => void;
};

const cache = new Map<string, CacheEntry>();
const failures = new Map<string, number>();
const inflight = new Map<string, InflightEntry>();
const epochs = new Map<string, number>();
const queue: QueueItem[] = [];
const listeners = new Set<(event: AgentAvatarCacheEvent) => void>();
let activeFetches = 0;
let generation = 0;

export function agentAvatarPath(orgId: string, agentId: string, version: string): string {
    const parameters = new URLSearchParams({ v: version });
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(
        agentId,
    )}/avatar?${parameters.toString()}`;
}

export function agentAvatarCacheKey(request: AgentAvatarRequest, version: string): string {
    return [request.orgId, request.agentId, version].join("\u0000");
}

function epochOf(key: string): number {
    return epochs.get(key) ?? 0;
}

function bumpEpoch(key: string): void {
    epochs.set(key, epochOf(key) + 1);
}

function createObjectUrl(bytes: Uint8Array, mimeType: string): string | null {
    try {
        return platform().imageUrls.create(bytes, mimeType);
    } catch {
        return null;
    }
}

function revokeObjectUrl(url: string): void {
    try {
        platform().imageUrls.revoke(url);
    } catch {
        return;
    }
}

function emit(event: AgentAvatarCacheEvent): void {
    for (const listener of [...listeners]) listener(event);
}

function enforceLimit(): void {
    while (cache.size > AGENT_AVATAR_CACHE_LIMIT) {
        const oldest = cache.entries().next();
        if (oldest.done === true) break;
        const [key, entry] = oldest.value;
        cache.delete(key);
        if (entry.url !== null) {
            const url = entry.url;
            entry.url = null;
            revokeObjectUrl(url);
            emit({ type: "evict", url });
        }
    }
}

function touchEntry(key: string, entry: CacheEntry): void {
    cache.delete(key);
    cache.set(key, entry);
    enforceLimit();
}

function expireEntry(key: string, entry: CacheEntry): void {
    if (entry.url !== null) {
        const url = entry.url;
        entry.url = null;
        revokeObjectUrl(url);
    }
    cache.delete(key);
    cache.set(key, entry);
}

function expiresAtFromHeaders(headers: Headers, now: number): number {
    const maxAge = parseAvatarMaxAge(headers.get("cache-control"));
    if (maxAge === null) return now;
    return now + maxAge * 1000;
}

export function agentAvatarCacheSize(): number {
    return cache.size;
}

export function subscribeAgentAvatarCache(
    listener: (event: AgentAvatarCacheEvent) => void,
): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function peekAgentAvatarSource(request: AgentAvatarRequest): AgentAvatarSource | null {
    const version = normalizeAvatarVersion(request.version);
    if (version === null) return null;
    const key = agentAvatarCacheKey(request, version);
    const entry = cache.get(key);
    if (entry === undefined) return null;
    const now = Date.now();
    if (entry.url === null || entry.expiresAt <= now) {
        expireEntry(key, entry);
        return null;
    }
    touchEntry(key, entry);
    return { url: entry.url, expiresAt: entry.expiresAt };
}

function pump(): void {
    while (activeFetches < AGENT_AVATAR_MAX_CONCURRENCY && queue.length > 0) {
        const next = queue.shift();
        next?.start();
    }
}

function enqueue(task: () => Promise<AgentAvatarSource | null>): InflightEntry {
    let cancelQueued: (() => void) | null = null;
    const promise = new Promise<AgentAvatarSource | null>((resolve) => {
        const item: QueueItem = {
            start: () => {
                activeFetches += 1;
                task()
                    .then((value) => resolve(value))
                    .catch(() => resolve(null))
                    .finally(() => {
                        activeFetches -= 1;
                        pump();
                    });
            },
            cancel: () => resolve(null),
        };
        cancelQueued = () => {
            const index = queue.indexOf(item);
            if (index < 0) return;
            queue.splice(index, 1);
            item.cancel();
        };
        if (activeFetches < AGENT_AVATAR_MAX_CONCURRENCY) {
            item.start();
        } else {
            queue.push(item);
        }
    });
    return {
        promise,
        cancel: () => {
            cancelQueued?.();
        },
    };
}

async function fetchAgentAvatar(
    key: string,
    request: AgentAvatarRequest,
    version: string,
    expectedGeneration: number,
    expectedEpoch: number,
    previous: CacheEntry | undefined,
): Promise<AgentAvatarSource | null> {
    const headers: Record<string, string> = {};
    if (previous !== undefined && previous.etag !== null) {
        headers["if-none-match"] = previous.etag;
    }
    try {
        const response = await requestBytes(agentAvatarPath(request.orgId, request.agentId, version), {
            headers,
        });
        if (expectedGeneration !== generation || expectedEpoch !== epochOf(key)) return null;
        const now = Date.now();
        if (response.status === 304) {
            if (previous === undefined) {
                throw new Error("agent avatar not modified without a cached copy");
            }
            const expiresAt = expiresAtFromHeaders(response.headers, now);
            const url = previous.url ?? createObjectUrl(previous.bytes, previous.mimeType);
            if (url === null) throw new Error("agent avatar object url unavailable");
            previous.url = url;
            previous.expiresAt = expiresAt;
            const etag = response.headers.get("etag");
            if (etag !== null) previous.etag = etag;
            failures.delete(key);
            touchEntry(key, previous);
            return { url, expiresAt };
        }
        if (response.status !== 200) {
            throw new Error(`agent avatar request answered ${response.status}`);
        }
        const url = createObjectUrl(response.bytes, response.mimeType);
        if (url === null) throw new Error("agent avatar object url unavailable");
        if (expectedGeneration !== generation || expectedEpoch !== epochOf(key)) {
            revokeObjectUrl(url);
            return null;
        }
        const entry: CacheEntry = {
            url,
            bytes: response.bytes,
            mimeType: response.mimeType,
            etag: response.headers.get("etag"),
            expiresAt: expiresAtFromHeaders(response.headers, now),
        };
        const existing = cache.get(key);
        if (existing !== undefined && existing.url !== null) {
            const stale = existing.url;
            existing.url = null;
            revokeObjectUrl(stale);
            emit({ type: "evict", url: stale });
        }
        cache.delete(key);
        cache.set(key, entry);
        enforceLimit();
        failures.delete(key);
        return { url, expiresAt: entry.expiresAt };
    } catch {
        if (expectedGeneration === generation && expectedEpoch === epochOf(key)) {
            failures.set(key, Date.now() + AGENT_AVATAR_FAILURE_TTL_MS);
            const stale = cache.get(key);
            if (stale !== undefined && stale.url === null) cache.delete(key);
        }
        return null;
    }
}

export async function requestAgentAvatarSource(
    request: AgentAvatarRequest,
): Promise<AgentAvatarSource | null> {
    const version = normalizeAvatarVersion(request.version);
    if (version === null) return null;
    const key = agentAvatarCacheKey(request, version);
    const now = Date.now();
    const failure = failures.get(key);
    if (failure !== undefined) {
        if (failure > now) return null;
        failures.delete(key);
    }
    const cached = cache.get(key);
    if (cached !== undefined) {
        if (cached.url !== null && cached.expiresAt > now) {
            touchEntry(key, cached);
            return { url: cached.url, expiresAt: cached.expiresAt };
        }
        if (cached.url !== null) {
            const stale = cached.url;
            cached.url = null;
            revokeObjectUrl(stale);
        }
    }
    const pending = inflight.get(key);
    if (pending !== undefined) return pending.promise;
    const expectedGeneration = generation;
    const expectedEpoch = epochOf(key);
    const started = enqueue(() =>
        fetchAgentAvatar(key, request, version, expectedGeneration, expectedEpoch, cached),
    );
    const entry: InflightEntry = {
        promise: started.promise.finally(() => {
            if (inflight.get(key) === entry) inflight.delete(key);
        }),
        cancel: started.cancel,
    };
    inflight.set(key, entry);
    return entry.promise;
}

export function invalidateAgentAvatar(orgId: string, agentId: string): void {
    const prefix = `${orgId}\u0000${agentId}\u0000`;
    const keys = new Set<string>([...cache.keys(), ...inflight.keys(), ...failures.keys()]);
    for (const key of keys) {
        if (!key.startsWith(prefix)) continue;
        bumpEpoch(key);
        failures.delete(key);
        const pending = inflight.get(key);
        if (pending !== undefined) {
            inflight.delete(key);
            pending.cancel();
        }
        const entry = cache.get(key);
        if (entry !== undefined) {
            cache.delete(key);
            if (entry.url !== null) {
                const url = entry.url;
                entry.url = null;
                revokeObjectUrl(url);
                emit({ type: "evict", url });
            }
        }
    }
    emit({ type: "invalidate", orgId, agentId });
}

export function clearAgentAvatarCache(): void {
    generation += 1;
    for (const entry of cache.values()) {
        if (entry.url !== null) {
            const url = entry.url;
            entry.url = null;
            revokeObjectUrl(url);
        }
    }
    cache.clear();
    failures.clear();
    inflight.clear();
    epochs.clear();
    const dropped = queue.splice(0);
    for (const item of dropped) item.cancel();
    emit({ type: "clear" });
}

export function useAgentAvatarSource(
    orgId: string,
    agentId: string,
    version: string | null | undefined,
): string | null {
    const normalized = normalizeAvatarVersion(version);
    const [url, setUrl] = useState<string | null>(() =>
        orgId === "" || agentId === "" || normalized === null
            ? null
            : peekAgentAvatarSource({ orgId, agentId, version: normalized })?.url ?? null,
    );

    useLayoutEffect(() => {
        if (orgId === "" || agentId === "" || normalized === null) {
            setUrl(null);
            return;
        }
        let alive = true;
        let sequence = 0;
        const request = { orgId, agentId, version: normalized };
        const load = () => {
            const current = ++sequence;
            const peeked = peekAgentAvatarSource(request);
            if (peeked !== null) {
                if (alive) setUrl(peeked.url);
                return;
            }
            void requestAgentAvatarSource(request).then((source) => {
                if (alive && current === sequence) setUrl(source?.url ?? null);
            });
        };
        load();
        const unsubscribe = subscribeAgentAvatarCache((event) => {
            if (!alive) return;
            if (event.type === "evict") {
                setUrl((current) => (current === event.url ? null : current));
                return;
            }
            load();
        });
        return () => {
            alive = false;
            unsubscribe();
        };
    }, [orgId, agentId, normalized]);

    return url;
}
