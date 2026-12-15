import { useCallback, useEffect, useRef, useState } from "react";
import { fetchAttachment } from "../api/conversationFiles";

export const ATTACHMENT_MAX_IN_FLIGHT = 3;
export const ATTACHMENT_CACHE_BYTES = 64 * 1024 * 1024;
export const ATTACHMENT_NEAR_MARGIN = "200px";

export type AttachmentSourceStatus = "idle" | "loading" | "ready" | "error";

export type UseAttachmentSourceOptions = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    enabled?: boolean;
};

export type AttachmentSourceState = {
    status: AttachmentSourceStatus;
    url: string | null;
    blob: Blob | null;
    targetRef: (node: HTMLElement | null) => void;
    retry: () => void;
    ensure: () => Promise<Blob>;
};

type CacheEntry = {
    blob: Blob;
    bytes: number;
    lastUsed: number;
};

type QueueTask = {
    start: () => void;
    cancel: () => void;
};

const cache = new Map<string, CacheEntry>();
const inflight = new Map<string, Promise<Blob>>();
const queue: QueueTask[] = [];
const clearListeners = new Set<() => void>();
let cacheBytes = 0;
let activeFetches = 0;
let generation = 0;
let activeOrg: string | null = null;

function attachmentKey(
    orgId: string,
    conversationId: string,
    attachmentId: string,
): string {
    return [orgId, conversationId, attachmentId].join("\u0000");
}

function staleError(): Error {
    const error = new Error("attachment request was cleared");
    error.name = "AbortError";
    return error;
}

function notifyClear(): void {
    for (const listener of [...clearListeners]) listener();
}

function cacheBlob(key: string, blob: Blob): void {
    const bytes = typeof blob.size === "number" ? blob.size : 0;
    const existing = cache.get(key);
    if (existing !== undefined) {
        cacheBytes -= existing.bytes;
        cache.delete(key);
    }
    if (bytes > ATTACHMENT_CACHE_BYTES) return;
    while (cache.size > 0 && cacheBytes + bytes > ATTACHMENT_CACHE_BYTES) {
        let oldestKey: string | null = null;
        let oldest = Number.POSITIVE_INFINITY;
        for (const [candidate, entry] of cache) {
            if (entry.lastUsed < oldest) {
                oldest = entry.lastUsed;
                oldestKey = candidate;
            }
        }
        if (oldestKey === null) break;
        const evicted = cache.get(oldestKey);
        if (evicted !== undefined) cacheBytes -= evicted.bytes;
        cache.delete(oldestKey);
    }
    cache.set(key, { blob, bytes, lastUsed: Date.now() });
    cacheBytes += bytes;
}

function pump(): void {
    while (activeFetches < ATTACHMENT_MAX_IN_FLIGHT && queue.length > 0) {
        const next = queue.shift();
        next?.start();
    }
}

function enqueue(task: () => Promise<Blob>, expectedGeneration: number): Promise<Blob> {
    return new Promise<Blob>((resolve, reject) => {
        const start = () => {
            if (expectedGeneration !== generation) {
                reject(staleError());
                pump();
                return;
            }
            activeFetches += 1;
            task()
                .then(resolve)
                .catch(reject)
                .finally(() => {
                    if (expectedGeneration === generation) {
                        activeFetches = Math.max(0, activeFetches - 1);
                        pump();
                    }
                });
        };
        if (expectedGeneration !== generation) {
            reject(staleError());
            return;
        }
        if (activeFetches < ATTACHMENT_MAX_IN_FLIGHT) {
            start();
        } else {
            queue.push({ start, cancel: () => reject(staleError()) });
        }
    });
}

export function clearAttachmentSources(): void {
    generation += 1;
    activeFetches = 0;
    cache.clear();
    cacheBytes = 0;
    inflight.clear();
    activeOrg = null;
    const dropped = queue.splice(0);
    for (const item of dropped) item.cancel();
    notifyClear();
}

function activateOrg(orgId: string): void {
    if (activeOrg !== null && activeOrg !== orgId) clearAttachmentSources();
    activeOrg = orgId;
}

export function attachmentCacheBytes(): number {
    return cacheBytes;
}

export function subscribeAttachmentClear(listener: () => void): () => void {
    clearListeners.add(listener);
    return () => {
        clearListeners.delete(listener);
    };
}

export async function requestAttachmentBlob(
    orgId: string,
    conversationId: string,
    attachmentId: string,
): Promise<Blob> {
    const key = attachmentKey(orgId, conversationId, attachmentId);
    const cached = cache.get(key);
    if (cached !== undefined) {
        cached.lastUsed = Date.now();
        return cached.blob;
    }
    const pending = inflight.get(key);
    if (pending !== undefined) return pending;
    const expected = generation;
    const promise = enqueue(async () => {
        const response = await fetchAttachment(orgId, conversationId, attachmentId);
        if (response.status !== 200) {
            throw new Error(`attachment request answered ${response.status}`);
        }
        return response.blob;
    }, expected)
        .then((blob) => {
            if (expected !== generation) throw staleError();
            cacheBlob(key, blob);
            return blob;
        })
        .finally(() => {
            if (inflight.get(key) === promise) inflight.delete(key);
        });
    inflight.set(key, promise);
    return promise;
}

function revokeUrl(url: string | null): void {
    if (url === null) return;
    try {
        URL.revokeObjectURL(url);
    } catch {
        return;
    }
}

export function useAttachmentSource({
    orgId,
    conversationId,
    attachmentId,
    enabled = true,
}: UseAttachmentSourceOptions): AttachmentSourceState {
    const [status, setStatus] = useState<AttachmentSourceStatus>(enabled ? "idle" : "error");
    const [url, setUrl] = useState<string | null>(null);
    const [blob, setBlob] = useState<Blob | null>(null);
    const blobRef = useRef<Blob | null>(null);
    blobRef.current = blob;
    const urlRef = useRef<string | null>(null);
    const [target, setTarget] = useState<HTMLElement | null>(null);
    const key = attachmentKey(orgId, conversationId, attachmentId);
    const [visibleKey, setVisibleKey] = useState<string | null>(null);
    const visible = enabled && visibleKey === key;
    const [attempt, setAttempt] = useState(0);

    const setTargetRef = useCallback((node: HTMLElement | null) => {
        setTarget(node);
    }, []);

    const dropUrl = useCallback(() => {
        const current = urlRef.current;
        urlRef.current = null;
        revokeUrl(current);
        setUrl(null);
    }, []);

    useEffect(() => {
        const listener = () => {
            const current = urlRef.current;
            urlRef.current = null;
            revokeUrl(current);
            setUrl(null);
            setBlob(null);
            blobRef.current = null;
            setStatus(enabled ? "idle" : "error");
        };
        return subscribeAttachmentClear(listener);
    }, [enabled]);

    useEffect(() => {
        activateOrg(orgId);
    }, [orgId]);

    useEffect(() => {
        setStatus(enabled ? "idle" : "error");
        setBlob(null);
        blobRef.current = null;
        dropUrl();
    }, [enabled, key, dropUrl]);

    useEffect(() => {
        if (!enabled || visible || target === null) return;
        if (typeof IntersectionObserver === "undefined") {
            setVisibleKey(key);
            return;
        }
        const observer = new IntersectionObserver(
            (entries) => {
                if (entries.some((entry) => entry.isIntersecting)) setVisibleKey(key);
            },
            { rootMargin: ATTACHMENT_NEAR_MARGIN },
        );
        observer.observe(target);
        return () => observer.disconnect();
    }, [enabled, visible, target, key]);

    useEffect(() => {
        if (!enabled || !visible) return;
        let active = true;
        setStatus("loading");
        requestAttachmentBlob(orgId, conversationId, attachmentId)
            .then((loaded) => {
                if (!active) return;
                let objectUrl: string | null = null;
                try {
                    objectUrl = URL.createObjectURL(loaded);
                } catch {
                    objectUrl = null;
                }
                if (objectUrl === null) {
                    setStatus("error");
                    return;
                }
                const previous = urlRef.current;
                urlRef.current = objectUrl;
                revokeUrl(previous);
                blobRef.current = loaded;
                setBlob(loaded);
                setUrl(objectUrl);
                setStatus("ready");
            })
            .catch((error: unknown) => {
                if (!active) return;
                if (
                    typeof error === "object" &&
                    error !== null &&
                    (error as { name?: unknown }).name === "AbortError"
                ) {
                    return;
                }
                setStatus("error");
            });
        return () => {
            active = false;
            const current = urlRef.current;
            urlRef.current = null;
            revokeUrl(current);
            setUrl(null);
        };
    }, [enabled, visible, key, orgId, conversationId, attachmentId, attempt]);

    const retry = useCallback(() => {
        if (!enabled) return;
        const current = urlRef.current;
        urlRef.current = null;
        revokeUrl(current);
        setUrl(null);
        setBlob(null);
        blobRef.current = null;
        setStatus("loading");
        setVisibleKey(key);
        setAttempt((value) => value + 1);
    }, [enabled, key]);

    const ensure = useCallback((): Promise<Blob> => {
        if (blobRef.current !== null) return Promise.resolve(blobRef.current);
        if (!enabled) return Promise.reject(new Error("attachment is unavailable"));
        return requestAttachmentBlob(orgId, conversationId, attachmentId);
    }, [enabled, orgId, conversationId, attachmentId]);

    return { status, url, blob, targetRef: setTargetRef, retry, ensure };
}
