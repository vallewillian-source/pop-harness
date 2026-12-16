import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";
import { setToken } from "./client";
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
    } as unknown as Response;
}

beforeEach(() => {
    installObjectUrls();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAgentAvatarCache();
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
});
