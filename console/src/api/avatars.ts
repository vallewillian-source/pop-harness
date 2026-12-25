import { requestBytes } from "./client";
import { platform } from "../platform";

export type AvatarKind = "contact" | "account";

export type AvatarRequest = {
    orgId: string;
    conversationId?: string;
    contactId?: string;
    kind?: AvatarKind;
    version: string | null | undefined;
};

export type AvatarSource = {
    url: string;
    expiresAt: number;
};

export type MessageAvatarVersions = {
    contact: string | null;
    account: string | null;
};

export type AvatarConversationFields = {
    channel?: string | null;
    integration_id?: string | null;
    external_peer?: string | null;
    avatar_version?: string | null;
};

export type AvatarCacheEvent =
    | { type: "clear" }
    | { type: "evict"; url: string };

export const AVATAR_MAX_CONCURRENCY = 4;
export const AVATAR_CACHE_LIMIT = 300;
export const AVATAR_FAILURE_TTL_MS = 5 * 60_000;

type CacheEntry = {
    url: string | null;
    bytes: Uint8Array;
    mimeType: string;
    etag: string | null;
    expiresAt: number;
};

type FailureEntry = {
    expiresAt: number;
};

type QueueItem = {
    start: () => void;
    cancel: () => void;
};

const cache = new Map<string, CacheEntry>();
const failures = new Map<string, FailureEntry>();
const inflight = new Map<string, Promise<AvatarSource | null>>();
const queue: QueueItem[] = [];
const listeners = new Set<(event: AvatarCacheEvent) => void>();
let activeFetches = 0;
let generation = 0;

export function normalizeAvatarVersion(version: string | null | undefined): string | null {
    if (typeof version !== "string") return null;
    const trimmed = version.trim();
    return trimmed === "" ? null : trimmed;
}

export function isWhatsappAvatarConversation(conversation: AvatarConversationFields): boolean {
    const integration = conversation.integration_id?.trim() ?? "";
    const peer = conversation.external_peer?.trim() ?? "";
    return conversation.channel === "whatsapp" && integration !== "" && peer !== "";
}

export function conversationContactAvatarVersion(
    conversation: AvatarConversationFields,
): string | null {
    if (!isWhatsappAvatarConversation(conversation)) return null;
    return normalizeAvatarVersion(conversation.avatar_version);
}

export function isGroupPeer(peer: string | null | undefined): boolean {
    return (peer ?? "").trim().endsWith("@g.us");
}

export function isContactAvatarRequest(request: AvatarRequest): boolean {
    return typeof request.contactId === "string" && request.contactId.trim() !== "";
}

export function avatarPath(
    orgId: string,
    conversationId: string,
    kind: AvatarKind,
    version: string,
): string {
    const parameters = new URLSearchParams({ kind, v: version });
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/conversations/${encodeURIComponent(
        conversationId,
    )}/avatar?${parameters.toString()}`;
}

export function contactAvatarPath(orgId: string, contactId: string, version: string): string {
    const parameters = new URLSearchParams({ v: version });
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/contacts/${encodeURIComponent(
        contactId,
    )}/avatar?${parameters.toString()}`;
}

export function avatarRequestPath(request: AvatarRequest, version: string): string {
    if (isContactAvatarRequest(request)) {
        return contactAvatarPath(request.orgId, request.contactId ?? "", version);
    }
    return avatarPath(
        request.orgId,
        request.conversationId ?? "",
        request.kind ?? "contact",
        version,
    );
}

export function avatarCacheKey(request: AvatarRequest, version: string): string {
    const target = isContactAvatarRequest(request)
        ? ["contact", request.contactId ?? ""]
        : ["conversation", request.conversationId ?? "", request.kind ?? "contact"];
    return [request.orgId, ...target, version].join("\u0000");
}

export function parseAvatarMaxAge(cacheControl: string | null): number | null {
    if (cacheControl === null) return null;
    const match = /(?:^|,)\s*max-age\s*=\s*"?(\d+)"?/i.exec(cacheControl);
    if (match === null) return null;
    const seconds = Number(match[1]);
    if (!Number.isSafeInteger(seconds) || seconds < 0) return null;
    return seconds;
}

function expiresAtFromHeaders(headers: Headers, now: number): number {
    const maxAge = parseAvatarMaxAge(headers.get("cache-control"));
    if (maxAge === null) return now;
    return now + maxAge * 1000;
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

function emit(event: AvatarCacheEvent): void {
    for (const listener of [...listeners]) listener(event);
}

function enforceLimit(): void {
    while (cache.size > AVATAR_CACHE_LIMIT) {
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

export function avatarCacheSize(): number {
    return cache.size;
}

export function subscribeAvatarCache(listener: (event: AvatarCacheEvent) => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function peekAvatarSource(request: AvatarRequest): AvatarSource | null {
    const version = normalizeAvatarVersion(request.version);
    if (version === null) return null;
    const key = avatarCacheKey(request, version);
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
    while (activeFetches < AVATAR_MAX_CONCURRENCY && queue.length > 0) {
        const next = queue.shift();
        next?.start();
    }
}

function enqueue(
    task: () => Promise<AvatarSource | null>,
    expectedGeneration: number,
): Promise<AvatarSource | null> {
    return new Promise((resolve) => {
        const start = () => {
            if (expectedGeneration !== generation) {
                resolve(null);
                pump();
                return;
            }
            activeFetches += 1;
            task()
                .then((value) => resolve(value))
                .catch(() => resolve(null))
                .finally(() => {
                    activeFetches -= 1;
                    pump();
                });
        };
        if (expectedGeneration !== generation) {
            resolve(null);
            return;
        }
        if (activeFetches < AVATAR_MAX_CONCURRENCY) {
            start();
        } else {
            queue.push({ start, cancel: () => resolve(null) });
        }
    });
}

async function fetchAvatar(
    key: string,
    request: AvatarRequest,
    version: string,
    expectedGeneration: number,
    previous: CacheEntry | undefined,
): Promise<AvatarSource | null> {
    if (expectedGeneration !== generation) return null;
    const headers: Record<string, string> = {};
    if (previous !== undefined && previous.etag !== null) {
        headers["if-none-match"] = previous.etag;
    }
    try {
        const response = await requestBytes(avatarRequestPath(request, version), { headers });
        if (expectedGeneration !== generation) return null;
        const now = Date.now();
        if (response.status === 304) {
            if (previous === undefined) {
                throw new Error("avatar not modified without a cached copy");
            }
            const expiresAt = expiresAtFromHeaders(response.headers, now);
            const url = previous.url ?? createObjectUrl(previous.bytes, previous.mimeType);
            if (url === null) throw new Error("avatar object url unavailable");
            previous.url = url;
            previous.expiresAt = expiresAt;
            const etag = response.headers.get("etag");
            if (etag !== null) previous.etag = etag;
            failures.delete(key);
            touchEntry(key, previous);
            return { url, expiresAt };
        }
        if (response.status !== 200) {
            throw new Error(`avatar request answered ${response.status}`);
        }
        const url = createObjectUrl(response.bytes, response.mimeType);
        if (url === null) throw new Error("avatar object url unavailable");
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
        if (expectedGeneration === generation) {
            failures.set(key, { expiresAt: Date.now() + AVATAR_FAILURE_TTL_MS });
            const stale = cache.get(key);
            if (stale !== undefined && stale.url === null) cache.delete(key);
        }
        return null;
    }
}

export async function requestAvatarSource(request: AvatarRequest): Promise<AvatarSource | null> {
    const version = normalizeAvatarVersion(request.version);
    if (version === null) return null;
    const key = avatarCacheKey(request, version);
    const now = Date.now();
    const failure = failures.get(key);
    if (failure !== undefined) {
        if (failure.expiresAt > now) return null;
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
    if (pending !== undefined) return pending;
    const expectedGeneration = generation;
    const task = enqueue(
        () => fetchAvatar(key, request, version, expectedGeneration, cached),
        expectedGeneration,
    );
    const promise = task.finally(() => {
        if (inflight.get(key) === promise) inflight.delete(key);
    });
    inflight.set(key, promise);
    return promise;
}

export function clearAvatarCache(): void {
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
    const dropped = queue.splice(0);
    for (const item of dropped) item.cancel();
    emit({ type: "clear" });
}
