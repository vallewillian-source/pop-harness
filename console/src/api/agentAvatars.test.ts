import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";
import { setToken } from "./client";
import { configurePlatform, platform } from "../platform";
import {
    AGENT_AVATAR_CACHE_LIMIT,
    AGENT_AVATAR_MAX_CONCURRENCY,
    agentAvatarCacheKey,
    agentAvatarCacheSize,
    agentAvatarPath,
    clearAgentAvatarCache,
    invalidateAgentAvatar,
    peekAgentAvatarSource,
    requestAgentAvatarSource,
    useAgentAvatarSource,
    type AgentAvatarRequest,
} from "./agentAvatars";
import { FakeServer } from "../testing/server";

const defaults = platform();
const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

function installObjectUrls(): void {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
}

function request(overrides: Partial<AgentAvatarRequest> = {}): AgentAvatarRequest {
    return { orgId: "org_1", agentId: "ag_1", version: "v1", ...overrides };
}

function avatarResponse(options: {
    status?: number;
    body?: string;
    maxAge?: number | null;
    etag?: string | null;
} = {}) {
    const headers: Record<string, string> = {};
    if (options.maxAge !== undefined && options.maxAge !== null) {
        headers["cache-control"] = `private, max-age=${options.maxAge}, immutable`;
    }
    if (options.etag !== undefined && options.etag !== null) {
        headers.etag = options.etag;
    }
    const status = options.status ?? 200;
    return {
        status,
        ...(status === 200 ? { text: options.body ?? "image-bytes" } : {}),
        headers,
        ...(status === 404
            ? { body: { code: "avatar_unavailable", message: "no avatar", details: null } }
            : {}),
    };
}

function fakeFetchResponse(options: {
    status: number;
    headers?: Record<string, string>;
    text?: string;
}): Response {
    const content = options.text ?? "";
    return {
        status: options.status,
        ok: options.status >= 200 && options.status < 300,
        headers: new Headers(options.headers ?? {}),
        text: async () => content,
        json: async () => JSON.parse(content),
        blob: async () => new Blob([content]),
        arrayBuffer: async () => new TextEncoder().encode(content).buffer,
    } as unknown as Response;
}

function avatarFetchResponse(text: string): Response {
    return fakeFetchResponse({
        status: 200,
        headers: { "cache-control": "private, max-age=3600, immutable", etag: `"${text}"` },
        text,
    });
}

function controllableFetch() {
    const pending: Array<{ url: string; resolve: (response: Response) => void }> = [];
    const fetchMock = vi.fn((input: RequestInfo | URL) => {
        const url =
            typeof input === "string"
                ? input
                : input instanceof URL
                  ? input.toString()
                  : input.url;
        return new Promise<Response>((resolve) => {
            pending.push({ url, resolve });
        });
    });
    vi.stubGlobal("fetch", fetchMock);
    return { pending, fetchMock };
}

beforeEach(() => {
    installObjectUrls();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAgentAvatarCache();
    configurePlatform(defaults);
    setToken(null);
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

describe("agent avatar paths and keys", () => {
    it("builds the authenticated agent avatar route and keys by org, agent and version", () => {
        expect(agentAvatarPath("org_1", "ag_1", "abc123")).toBe(
            "/admin/v1/orgs/org_1/agents/ag_1/avatar?v=abc123",
        );
        expect(agentAvatarPath("org 1", "ag/1", "v 1")).not.toContain("http");
        expect(agentAvatarCacheKey(request(), "v1")).not.toBe(
            agentAvatarCacheKey(request({ orgId: "org_2" }), "v1"),
        );
        expect(agentAvatarCacheKey(request(), "v1")).not.toBe(
            agentAvatarCacheKey(request({ agentId: "ag_2" }), "v1"),
        );
        expect(agentAvatarCacheKey(request(), "v1")).not.toBe(
            agentAvatarCacheKey(request(), "v2"),
        );
    });
});

describe("agent avatar fetching", () => {
    it("does not fetch without a version", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        expect(await requestAgentAvatarSource(request({ version: null }))).toBeNull();
        expect(await requestAgentAvatarSource(request({ version: "   " }))).toBeNull();
        expect(await requestAgentAvatarSource(request({ version: undefined }))).toBeNull();
        expect(server.calls).toHaveLength(0);
    });

    it("fetches through the api with the bearer token and caches the blob url", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 3600, etag: '"v1"' }))
            .install();
        const loaded = await requestAgentAvatarSource(request());
        expect(loaded?.url).toBe("blob:agent-1");
        const [call] = server.callsFor("GET", "/avatar");
        expect(call?.url).toBe("/admin/v1/orgs/org_1/agents/ag_1/avatar?v=v1");
        expect(call?.headers["authorization"]).toMatch(/^Bearer /);
        expect(call?.url).not.toMatch(/https?:|9000|minio/i);

        const again = await requestAgentAvatarSource(request());
        expect(again?.url).toBe("blob:agent-1");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(peekAgentAvatarSource(request())?.url).toBe("blob:agent-1");
    });

    it("deduplicates parallel requests of the same agent avatar", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const loaded = await Promise.all(
            Array.from({ length: 20 }, () => requestAgentAvatarSource(request())),
        );
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(loaded.every((entry) => entry?.url === "blob:agent-1")).toBe(true);
    });

    it("keeps organizations and agents isolated under the same version", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const first = await requestAgentAvatarSource(request());
        const otherOrg = await requestAgentAvatarSource(request({ orgId: "org_2" }));
        const otherAgent = await requestAgentAvatarSource(request({ agentId: "ag_2" }));
        expect(first?.url).toBe("blob:agent-1");
        expect(otherOrg?.url).toBe("blob:agent-2");
        expect(otherAgent?.url).toBe("blob:agent-3");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(3);
    });

    it("limits concurrent fetches to four", async () => {
        const pending: Array<() => void> = [];
        let active = 0;
        let peak = 0;
        const fetchMock = vi.fn(
            () =>
                new Promise<Response>((resolve) => {
                    active += 1;
                    peak = Math.max(peak, active);
                    pending.push(() => {
                        active -= 1;
                        resolve(
                            fakeFetchResponse({
                                status: 200,
                                headers: {
                                    "cache-control": "private, max-age=60, immutable",
                                    etag: '"v1"',
                                },
                                text: "png",
                            }),
                        );
                    });
                }),
        );
        vi.stubGlobal("fetch", fetchMock);
        const loads = Array.from({ length: 6 }, (_, index) =>
            requestAgentAvatarSource(request({ agentId: `ag_${index + 1}` })),
        );
        await Promise.resolve();
        await Promise.resolve();
        expect(peak).toBe(AGENT_AVATAR_MAX_CONCURRENCY);
        expect(fetchMock).toHaveBeenCalledTimes(AGENT_AVATAR_MAX_CONCURRENCY);

        while (pending.length > 0) {
            pending.shift()?.();
            await Promise.resolve();
            await Promise.resolve();
        }
        const loaded = await Promise.all(loads);
        expect(loaded.every((entry) => entry !== null)).toBe(true);
        expect(fetchMock).toHaveBeenCalledTimes(6);
    });

    it("revalidates with the stored ETag after expiry and refreshes on 304", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let calls = 0;
        const server = new FakeServer()
            .respond("GET", "/avatar", (call) => {
                calls += 1;
                if (calls === 1) return avatarResponse({ maxAge: 60, etag: '"v1"' });
                expect(call.headers["if-none-match"]).toBe('"v1"');
                return avatarResponse({ status: 304, maxAge: 120, etag: '"v1"' });
            })
            .install();
        const first = await requestAgentAvatarSource(request());
        expect(first?.url).toBe("blob:agent-1");

        vi.advanceTimersByTime(60_000);
        const revalidated = await requestAgentAvatarSource(request());
        expect(revalidated?.expiresAt).toBe(Date.now() + 120_000);
        expect(peekAgentAvatarSource(request())?.url).not.toBeNull();
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });

    it("memoizes a 404 for five minutes and invalidateAgentAvatar retries at once", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", "/avatar", () => {
                attempts += 1;
                return attempts === 1
                    ? avatarResponse({ status: 404 })
                    : avatarResponse({ maxAge: 60, etag: '"v1"' });
            })
            .install();
        expect(await requestAgentAvatarSource(request())).toBeNull();
        expect(await requestAgentAvatarSource(request())).toBeNull();
        expect(attempts).toBe(1);

        invalidateAgentAvatar("org_1", "ag_1");
        const retried = await requestAgentAvatarSource(request());
        expect(retried?.url).toBe("blob:agent-1");
        expect(attempts).toBe(2);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });

    it("restarts an in-flight fetch when its agent is invalidated and keeps the new avatar", async () => {
        const { pending, fetchMock } = controllableFetch();
        const first = requestAgentAvatarSource(request());
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));

        invalidateAgentAvatar("org_1", "ag_1");
        const second = requestAgentAvatarSource(request());
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));

        pending[0]?.resolve(avatarFetchResponse("old"));
        expect(await first).toBeNull();
        pending[1]?.resolve(avatarFetchResponse("new"));
        const resolved = await second;
        expect(resolved?.url).toBe("blob:agent-1");
        expect(peekAgentAvatarSource(request())?.url).toBe("blob:agent-1");
        expect(createObjectURL).toHaveBeenCalledTimes(1);
    });

    it("cancels a queued request for an invalidated agent and serves the fresh fetch", async () => {
        const { pending, fetchMock } = controllableFetch();
        const blockers = Array.from({ length: AGENT_AVATAR_MAX_CONCURRENCY }, (_, index) =>
            requestAgentAvatarSource(request({ agentId: `ag_block_${index}` })),
        );
        const stale = requestAgentAvatarSource(request());
        expect(fetchMock).toHaveBeenCalledTimes(AGENT_AVATAR_MAX_CONCURRENCY);

        invalidateAgentAvatar("org_1", "ag_1");
        const fresh = requestAgentAvatarSource(request());
        expect(pending).toHaveLength(AGENT_AVATAR_MAX_CONCURRENCY);

        pending[0]?.resolve(avatarFetchResponse("blocker"));
        await blockers[0];
        await waitFor(() => expect(pending).toHaveLength(AGENT_AVATAR_MAX_CONCURRENCY + 1));
        const freshPending = pending[AGENT_AVATAR_MAX_CONCURRENCY];
        expect(freshPending?.url).toContain("/agents/ag_1/avatar");
        freshPending?.resolve(avatarFetchResponse("fresh"));

        expect(await stale).toBeNull();
        expect((await fresh)?.url).not.toBeNull();
        for (let index = 1; index < AGENT_AVATAR_MAX_CONCURRENCY; index += 1) {
            pending[index]?.resolve(avatarFetchResponse("blocker"));
        }
        await Promise.all(blockers);
    });

    it("invalidateAgentAvatar revokes only that agent entries across versions", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 600, etag: '"v1"' }))
            .install();
        await requestAgentAvatarSource(request());
        await requestAgentAvatarSource(request({ version: "v2" }));
        await requestAgentAvatarSource(request({ agentId: "ag_2" }));
        expect(agentAvatarCacheSize()).toBe(3);

        invalidateAgentAvatar("org_1", "ag_1");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-1");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-2");
        expect(revokeObjectURL).not.toHaveBeenCalledWith("blob:agent-3");
        expect(peekAgentAvatarSource(request())).toBeNull();
        expect(peekAgentAvatarSource(request({ agentId: "ag_2" }))?.url).toBe("blob:agent-3");
        expect(agentAvatarCacheSize()).toBe(1);

        const refetched = await requestAgentAvatarSource(request());
        expect(refetched?.url).toBe("blob:agent-4");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(4);
    });

    it("evicts the least recently used entry beyond the cache limit", async () => {
        new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 600, etag: '"v1"' }))
            .install();
        await Promise.all(
            Array.from({ length: AGENT_AVATAR_CACHE_LIMIT }, (_, index) =>
                requestAgentAvatarSource(request({ agentId: `ag_${index + 1}` })),
            ),
        );
        expect(agentAvatarCacheSize()).toBe(AGENT_AVATAR_CACHE_LIMIT);
        expect(revokeObjectURL).not.toHaveBeenCalled();

        expect(peekAgentAvatarSource(request({ agentId: "ag_1" }))?.url).toBe("blob:agent-1");
        await requestAgentAvatarSource(
            request({ agentId: `ag_${AGENT_AVATAR_CACHE_LIMIT + 1}` }),
        );
        expect(agentAvatarCacheSize()).toBe(AGENT_AVATAR_CACHE_LIMIT);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-2");
        expect(peekAgentAvatarSource(request({ agentId: "ag_2" }))).toBeNull();
        expect(peekAgentAvatarSource(request({ agentId: "ag_1" }))?.url).toBe("blob:agent-1");
    });

    it("builds agent avatar URLs from bytes through the platform factory and revokes them on invalidation", async () => {
        const create = vi.fn(
            (bytes: Uint8Array, mimeType: string) =>
                `data:${mimeType};base64,${bytes.length}`,
        );
        const revoke = vi.fn();
        configurePlatform({ imageUrls: { create, revoke } });
        const server = new FakeServer()
            .respond("GET", "/avatar", {
                status: 200,
                text: "image-bytes",
                headers: {
                    "content-type": "image/png",
                    "cache-control": "private, max-age=600, immutable",
                    etag: '"v1"',
                },
            })
            .install();

        const loaded = await requestAgentAvatarSource(request());
        expect(loaded?.url).toBe("data:image/png;base64,11");
        expect(new TextDecoder().decode(create.mock.calls[0]?.[0])).toBe("image-bytes");
        expect(create.mock.calls[0]?.[1]).toBe("image/png");

        invalidateAgentAvatar("org_1", "ag_1");
        expect(revoke).toHaveBeenCalledWith("data:image/png;base64,11");
        expect(peekAgentAvatarSource(request())).toBeNull();
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
    });

    it("clearAgentAvatarCache revokes every url and empties the cache", async () => {
        new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        await requestAgentAvatarSource(request());
        await requestAgentAvatarSource(request({ agentId: "ag_2" }));
        clearAgentAvatarCache();
        expect(agentAvatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-1");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-2");
        expect(peekAgentAvatarSource(request())).toBeNull();
    });
});

describe("useAgentAvatarSource", () => {
    it("resolves the blob url for a versioned avatar and stays null without a version", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const withoutVersion = renderHook(() => useAgentAvatarSource("org_1", "ag_1", null));
        expect(withoutVersion.result.current).toBeNull();
        expect(server.calls).toHaveLength(0);
        withoutVersion.unmount();

        const loaded = renderHook(() => useAgentAvatarSource("org_1", "ag_1", "v1"));
        await waitFor(() => expect(loaded.result.current).toBe("blob:agent-1"));
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
    });

    it("recovers the avatar when invalidation lands during the in-flight load", async () => {
        const { pending, fetchMock } = controllableFetch();
        const hook = renderHook(() => useAgentAvatarSource("org_1", "ag_1", "v1"));
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));

        act(() => {
            invalidateAgentAvatar("org_1", "ag_1");
        });
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));

        pending[1]?.resolve(avatarFetchResponse("new"));
        await waitFor(() => expect(hook.result.current).toBe("blob:agent-1"));

        pending[0]?.resolve(avatarFetchResponse("old"));
        await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-2"));
        expect(hook.result.current).toBe("blob:agent-1");
    });

    it("converges to the newest avatar after repeated invalidations during flight", async () => {
        const { pending, fetchMock } = controllableFetch();
        const hook = renderHook(() => useAgentAvatarSource("org_1", "ag_1", "v1"));
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));

        act(() => {
            invalidateAgentAvatar("org_1", "ag_1");
            invalidateAgentAvatar("org_1", "ag_1");
        });
        await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(3));

        pending[2]?.resolve(avatarFetchResponse("newest"));
        await waitFor(() => expect(hook.result.current).toBe("blob:agent-1"));

        await act(async () => {
            pending[0]?.resolve(avatarFetchResponse("old"));
            pending[1]?.resolve(avatarFetchResponse("older"));
            await new Promise<void>((resolve) => setTimeout(resolve, 0));
        });
        expect(hook.result.current).toBe("blob:agent-1");
        expect(peekAgentAvatarSource(request())?.url).toBe("blob:agent-1");
        expect(createObjectURL).toHaveBeenCalledTimes(1);
    });
});
