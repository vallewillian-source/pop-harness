import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setRefreshHandler, setToken } from "./client";
import { configurePlatform, platform } from "../platform";
import {
    AVATAR_CACHE_LIMIT,
    AVATAR_FAILURE_TTL_MS,
    AVATAR_MAX_CONCURRENCY,
    avatarCacheKey,
    avatarCacheSize,
    avatarPath,
    avatarRequestPath,
    clearAvatarCache,
    contactAvatarPath,
    conversationContactAvatarVersion,
    isContactAvatarRequest,
    isGroupPeer,
    isWhatsappAvatarConversation,
    normalizeAvatarVersion,
    parseAvatarMaxAge,
    peekAvatarSource,
    requestAvatarSource,
    subscribeAvatarCache,
    type AvatarRequest,
} from "./avatars";
import { FakeServer } from "../testing/server";

const defaults = platform();
const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

function installObjectUrls(): void {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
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

function request(overrides: Partial<AvatarRequest> = {}): AvatarRequest {
    return {
        orgId: "org_1",
        conversationId: "conv_1",
        kind: "contact",
        version: "v1",
        ...overrides,
    };
}

function avatarResponse(options: {
    status?: number;
    body?: string;
    maxAge?: number | null;
    etag?: string | null;
} = {}) {
    const headers: Record<string, string> = {};
    if (options.maxAge !== undefined && options.maxAge !== null) {
        headers["cache-control"] = `private, max-age=${options.maxAge}`;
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

beforeEach(() => {
    installObjectUrls();
    clearAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    configurePlatform(defaults);
    setRefreshHandler(null);
    setToken(null);
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

describe("avatar helpers", () => {
    it("builds a relative authorized route path and keys by organization, conversation, kind and version", () => {
        const path = avatarPath("org_1", "conv_1", "contact", "abc123");
        expect(path).toBe("/admin/v1/orgs/org_1/conversations/conv_1/avatar?kind=contact&v=abc123");
        expect(path).not.toMatch(/https?:|whatsapp|facebook/i);
        expect(avatarPath("org 1", "conv/1", "account", "v 1")).not.toContain("http");
        expect(avatarCacheKey(request(), "v1")).not.toBe(
            avatarCacheKey(request({ orgId: "org_2" }), "v1"),
        );
        expect(avatarCacheKey(request(), "v1")).not.toBe(
            avatarCacheKey(request({ conversationId: "conv_2" }), "v1"),
        );
        expect(avatarCacheKey(request(), "v1")).not.toBe(
            avatarCacheKey(request({ kind: "account" }), "v1"),
        );
        expect(avatarCacheKey(request(), "v1")).not.toBe(
            avatarCacheKey(request(), "v2"),
        );
    });

    it("builds a contact avatar route and isolates contact keys from conversations", () => {
        const path = contactAvatarPath("org_1", "contact_1", "abc123");
        expect(path).toBe("/admin/v1/orgs/org_1/contacts/contact_1/avatar?v=abc123");
        expect(path).not.toMatch(/https?:|whatsapp|facebook|conversations/i);
        expect(avatarRequestPath(request({ contactId: "contact_1" }), "abc123")).toBe(path);
        expect(avatarRequestPath(request(), "abc123")).toBe(
            "/admin/v1/orgs/org_1/conversations/conv_1/avatar?kind=contact&v=abc123",
        );
        expect(isContactAvatarRequest(request({ contactId: "contact_1" }))).toBe(true);
        expect(isContactAvatarRequest(request({ contactId: "   " }))).toBe(false);
        expect(isContactAvatarRequest(request())).toBe(false);
        const contactRequest = request({ contactId: "contact_1" });
        expect(avatarCacheKey(contactRequest, "v1")).not.toBe(
            avatarCacheKey(request(), "v1"),
        );
        expect(avatarCacheKey(contactRequest, "v1")).not.toBe(
            avatarCacheKey(request({ contactId: "contact_2" }), "v1"),
        );
        expect(avatarCacheKey(contactRequest, "v1")).not.toBe(
            avatarCacheKey(request({ orgId: "org_2", contactId: "contact_1" }), "v1"),
        );
        expect(avatarCacheKey(contactRequest, "v1")).not.toBe(
            avatarCacheKey(contactRequest, "v2"),
        );
    });

    it("normalizes versions and gates conversations to whatsapp peers with an integration", () => {
        expect(normalizeAvatarVersion(null)).toBeNull();
        expect(normalizeAvatarVersion(undefined)).toBeNull();
        expect(normalizeAvatarVersion("   ")).toBeNull();
        expect(normalizeAvatarVersion(" v1 ")).toBe("v1");

        expect(
            conversationContactAvatarVersion({
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: "v1",
            }),
        ).toBe("v1");
        expect(
            conversationContactAvatarVersion({
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "120363000000000000@g.us",
                avatar_version: "group-v1",
            }),
        ).toBe("group-v1");
        expect(
            conversationContactAvatarVersion({
                channel: "site",
                integration_id: "int_1",
                external_peer: "site-peer",
                avatar_version: "v1",
            }),
        ).toBeNull();
        expect(
            conversationContactAvatarVersion({
                channel: "internal",
                integration_id: "int_1",
                external_peer: "internal-peer",
                avatar_version: "v1",
            }),
        ).toBeNull();
        expect(
            conversationContactAvatarVersion({
                channel: "whatsapp",
                integration_id: null,
                external_peer: "5511000000000",
                avatar_version: "v1",
            }),
        ).toBeNull();
        expect(
            conversationContactAvatarVersion({
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "  ",
                avatar_version: "v1",
            }),
        ).toBeNull();
        expect(
            conversationContactAvatarVersion({
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: null,
            }),
        ).toBeNull();
        expect(
            isWhatsappAvatarConversation({
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "5511000000000",
            }),
        ).toBe(true);
        expect(isGroupPeer("120363000000000000@g.us")).toBe(true);
        expect(isGroupPeer("5511000000000@s.whatsapp.net")).toBe(false);
        expect(isGroupPeer(null)).toBe(false);
    });

    it("parses Cache-Control max-age values", () => {
        expect(parseAvatarMaxAge("private, max-age=120")).toBe(120);
        expect(parseAvatarMaxAge('private, max-age="45"')).toBe(45);
        expect(parseAvatarMaxAge("private, max-age=0")).toBe(0);
        expect(parseAvatarMaxAge("private")).toBeNull();
        expect(parseAvatarMaxAge("private, max-age=-1")).toBeNull();
        expect(parseAvatarMaxAge(null)).toBeNull();
    });
});

describe("avatar fetching", () => {
    it("does not fetch without a version and never requests a WhatsApp or Facebook host", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        expect(await requestAvatarSource(request({ version: null }))).toBeNull();
        expect(await requestAvatarSource(request({ version: "" }))).toBeNull();
        expect(await requestAvatarSource(request({ version: "   " }))).toBeNull();
        expect(await requestAvatarSource(request({ version: undefined }))).toBeNull();
        expect(server.calls).toHaveLength(0);

        const loaded = await requestAvatarSource(request());
        expect(loaded).toEqual({ url: "blob:avatar-1", expiresAt: expect.any(Number) });
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        for (const call of server.callsFor("GET", "/avatar")) {
            expect(call.url.startsWith("/admin/v1/orgs/org_1/conversations/conv_1/avatar?")).toBe(
                true,
            );
            expect(call.url).toContain("kind=contact&v=v1");
            expect(call.url).not.toMatch(/https?:|whatsapp|facebook|pps\.whatsapp\.net/i);
            expect(call.headers.authorization).toBe("Bearer poph_test_token");
        }
    });

    it("fetches a contact avatar through the contact route and deduplicates parallel requests", async () => {
        const server = new FakeServer()
            .respond("GET", "/contacts/contact_1/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .respond("GET", "/conversations/conv_1/avatar", avatarResponse({ maxAge: 60, etag: '"v2"' }))
            .install();
        const contactRequest = request({ contactId: "contact_1", conversationId: undefined });
        const loaded = await Promise.all(
            Array.from({ length: 20 }, () => requestAvatarSource(contactRequest)),
        );
        expect(server.callsFor("GET", "/contacts/contact_1/avatar")).toHaveLength(1);
        expect(loaded.every((entry) => entry?.url === "blob:avatar-1")).toBe(true);
        const call = server.callsFor("GET", "/contacts/contact_1/avatar")[0];
        expect(call?.url).toBe("/admin/v1/orgs/org_1/contacts/contact_1/avatar?v=v1");
        expect(call?.url).not.toMatch(/https?:|whatsapp|facebook|conversations/i);
        expect(call?.headers.authorization).toBe("Bearer poph_test_token");
        const conversation = await requestAvatarSource(request());
        expect(conversation?.url).toBe("blob:avatar-2");
        expect(server.callsFor("GET", "/conversations/conv_1/avatar")).toHaveLength(1);
    });

    it("deduplicates 50 parallel requests of the same contact into one fetch", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const loaded = await Promise.all(
            Array.from({ length: 50 }, () => requestAvatarSource(request())),
        );
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(loaded.every((entry) => entry?.url === "blob:avatar-1")).toBe(true);
        expect(createObjectURL).toHaveBeenCalledTimes(1);

        const again = await requestAvatarSource(request());
        expect(again?.url).toBe("blob:avatar-1");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
    });

    it("limits concurrent avatar fetches to four and drains the queue", async () => {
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
                                    "cache-control": "private, max-age=60",
                                    etag: '"v1"',
                                },
                                text: "png",
                            }),
                        );
                    });
                }),
        );
        vi.stubGlobal("fetch", fetchMock);
        const loads = Array.from({ length: 8 }, (_, index) =>
            requestAvatarSource(request({ conversationId: `conv_${index + 1}` })),
        );
        await Promise.resolve();
        await Promise.resolve();
        expect(peak).toBe(AVATAR_MAX_CONCURRENCY);
        expect(fetchMock).toHaveBeenCalledTimes(AVATAR_MAX_CONCURRENCY);

        while (pending.length > 0) {
            const finish = pending.shift();
            finish?.();
            await Promise.resolve();
            await Promise.resolve();
        }
        const loaded = await Promise.all(loads);
        expect(loaded.every((entry) => entry !== null)).toBe(true);
        expect(peak).toBe(AVATAR_MAX_CONCURRENCY);
        expect(fetchMock).toHaveBeenCalledTimes(8);
    });

    it("evicts and revokes the least recently used object URL beyond 300 entries", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 600, etag: '"v1"' }))
            .install();
        const first = request({ conversationId: "conv_1" });
        const second = request({ conversationId: "conv_2" });
        const loads = Array.from({ length: AVATAR_CACHE_LIMIT }, (_, index) =>
            requestAvatarSource(request({ conversationId: `conv_${index + 1}` })),
        );
        await Promise.all(loads);
        expect(avatarCacheSize()).toBe(AVATAR_CACHE_LIMIT);
        expect(revokeObjectURL).not.toHaveBeenCalled();

        expect(peekAvatarSource(first)?.url).toBe("blob:avatar-1");
        const extra = await requestAvatarSource(request({ conversationId: "conv_301" }));
        expect(extra?.url).not.toBeNull();
        expect(avatarCacheSize()).toBe(AVATAR_CACHE_LIMIT);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-2");
        expect(peekAvatarSource(second)).toBeNull();
        expect(peekAvatarSource(first)?.url).toBe("blob:avatar-1");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(AVATAR_CACHE_LIMIT + 1);
    });

    it("keeps organizations isolated even with the same conversation and version", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const first = await requestAvatarSource(request({ orgId: "org_1" }));
        const second = await requestAvatarSource(request({ orgId: "org_2" }));
        expect(first?.url).toBe("blob:avatar-1");
        expect(second?.url).toBe("blob:avatar-2");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
        const urls = server.callsFor("GET", "/avatar").map((call) => call.url);
        expect(urls[0]).toContain("/orgs/org_1/");
        expect(urls[1]).toContain("/orgs/org_2/");
        expect(peekAvatarSource(request({ orgId: "org_1" }))?.url).toBe("blob:avatar-1");
        expect(peekAvatarSource(request({ orgId: "org_2" }))?.url).toBe("blob:avatar-2");
    });

    it("clears cache, revokes object URLs and drops queued fetches on organization switch and sign-out", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const events: string[] = [];
        const unsubscribe = subscribeAvatarCache((event) =>
            events.push(event.type),
        );
        await requestAvatarSource(request({ conversationId: "conv_1" }));
        await requestAvatarSource(request({ conversationId: "conv_2" }));
        expect(avatarCacheSize()).toBe(2);
        clearAvatarCache();
        expect(avatarCacheSize()).toBe(0);
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-2");
        expect(peekAvatarSource(request({ conversationId: "conv_1" }))).toBeNull();
        expect(events).toContain("clear");
        unsubscribe();
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);

        await requestAvatarSource(request({ conversationId: "conv_1" }));
        expect(server.callsFor("GET", "/avatar")).toHaveLength(3);
        clearAvatarCache();

        const pending: Array<() => void> = [];
        let fetchCount = 0;
        vi.stubGlobal(
            "fetch",
            vi.fn(
                () =>
                    new Promise<Response>((resolve) => {
                        fetchCount += 1;
                        pending.push(() => {
                            resolve(
                                fakeFetchResponse({
                                    status: 200,
                                    headers: { "cache-control": "private, max-age=60" },
                                    text: "png",
                                }),
                            );
                        });
                    }),
            ),
        );
        const loads = Array.from({ length: 6 }, (_, index) =>
            requestAvatarSource(request({ conversationId: `conv_queue_${index + 1}` })),
        );
        await Promise.resolve();
        await Promise.resolve();
        expect(fetchCount).toBe(AVATAR_MAX_CONCURRENCY);
        clearAvatarCache();
        const queued = await Promise.all(loads.slice(AVATAR_MAX_CONCURRENCY));
        expect(queued).toEqual([null, null]);
        expect(fetchCount).toBe(AVATAR_MAX_CONCURRENCY);
        for (const finish of pending.splice(0)) finish();
        await Promise.resolve();
        await Promise.resolve();
        expect(avatarCacheSize()).toBe(0);
    });

    it("memoizes a 404 failure for five minutes without retrying", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", "/avatar", () => {
                attempts += 1;
                return avatarResponse({ status: 404 });
            })
            .install();
        expect(await requestAvatarSource(request())).toBeNull();
        expect(attempts).toBe(1);
        expect(await requestAvatarSource(request())).toBeNull();
        expect(await requestAvatarSource(request())).toBeNull();
        expect(attempts).toBe(1);

        vi.advanceTimersByTime(AVATAR_FAILURE_TTL_MS - 1);
        expect(await requestAvatarSource(request())).toBeNull();
        expect(attempts).toBe(1);

        vi.advanceTimersByTime(1);
        expect(await requestAvatarSource(request())).toBeNull();
        expect(attempts).toBe(2);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });

    it("memoizes a network failure for five minutes and retries with a new version", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let attempts = 0;
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => {
                attempts += 1;
                if (attempts === 1) throw new Error("offline");
                return fakeFetchResponse({
                    status: 200,
                    headers: { "cache-control": "private, max-age=60", etag: '"v2"' },
                    text: "png",
                });
            }),
        );
        expect(await requestAvatarSource(request())).toBeNull();
        expect(await requestAvatarSource(request())).toBeNull();
        expect(attempts).toBe(1);
        const nextVersion = await requestAvatarSource(request({ version: "v2" }));
        expect(nextVersion?.url).toBe("blob:avatar-1");
        expect(attempts).toBe(2);
    });

    it("refreshes an expired entry honoring max-age and revalidates with ETag on 304", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let calls = 0;
        const server = new FakeServer()
            .respond("GET", "/avatar", (call) => {
                calls += 1;
                if (calls === 1) {
                    return avatarResponse({ maxAge: 60, etag: '"v1"' });
                }
                if (calls === 2) {
                    expect(call.headers["if-none-match"]).toBe('"v1"');
                    return avatarResponse({ status: 304, maxAge: 120, etag: '"v1"' });
                }
                return avatarResponse({ maxAge: 60, etag: '"v2"', body: "new-bytes" });
            })
            .install();
        const first = await requestAvatarSource(request());
        expect(first?.url).toBe("blob:avatar-1");
        expect(peekAvatarSource(request())?.url).toBe("blob:avatar-1");

        vi.advanceTimersByTime(60_000);
        expect(peekAvatarSource(request())).toBeNull();
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");
        const revalidated = await requestAvatarSource(request());
        expect(revalidated?.url).toBe("blob:avatar-2");
        expect(revalidated?.expiresAt).toBe(Date.now() + 120_000);
        expect(createObjectURL).toHaveBeenCalledTimes(2);
        expect(peekAvatarSource(request())?.url).toBe("blob:avatar-2");

        vi.advanceTimersByTime(120_000);
        const replaced = await requestAvatarSource(request());
        expect(replaced?.url).toBe("blob:avatar-3");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-2");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(3);
    });

    it("builds avatar URLs from cached bytes through the platform factory and recreates them on 304", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        const create = vi.fn(
            (bytes: Uint8Array, mimeType: string) =>
                `data:${mimeType};base64,${Array.from(bytes).join(".")}`,
        );
        const revoke = vi.fn();
        configurePlatform({ imageUrls: { create, revoke } });
        let calls = 0;
        const server = new FakeServer()
            .respond(
                "GET",
                "/avatar",
                (call): { status: number; text?: string; headers: Record<string, string> } => {
                    calls += 1;
                    if (calls === 1) {
                        return {
                            status: 200,
                            text: "image-bytes",
                            headers: {
                                "content-type": "image/jpeg",
                                "cache-control": "private, max-age=60",
                                etag: '"v1"',
                            },
                        };
                    }
                    expect(call.headers["if-none-match"]).toBe('"v1"');
                    return {
                        status: 304,
                        headers: {
                            "cache-control": "private, max-age=120",
                            etag: '"v1"',
                        },
                    };
                },
            )
            .install();

        const first = await requestAvatarSource(request());
        expect(first?.url).toBe("data:image/jpeg;base64,105.109.97.103.101.45.98.121.116.101.115");
        expect(create).toHaveBeenCalledTimes(1);
        expect(create.mock.calls[0]?.[1]).toBe("image/jpeg");

        vi.advanceTimersByTime(60_000);
        const revalidated = await requestAvatarSource(request());
        expect(revalidated?.url).toBe(first?.url);
        expect(revalidated?.expiresAt).toBe(Date.now() + 120_000);
        expect(create).toHaveBeenCalledTimes(2);
        expect(create.mock.calls[1]?.[0]).toEqual(create.mock.calls[0]?.[0]);
        expect(create.mock.calls[1]?.[1]).toBe("image/jpeg");
        expect(revoke).toHaveBeenCalledWith(first?.url);
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });

    it("renews the session on 401 before reading avatar bytes", async () => {
        setRefreshHandler(async () => "poph_renewed_token");
        const server = new FakeServer()
            .respond("GET", "/avatar", (call) => {
                if (call.headers.authorization === "Bearer poph_renewed_token") {
                    return avatarResponse({ maxAge: 60, etag: '"v2"', body: "fresh-bytes" });
                }
                return { status: 401, body: { code: "unauthorized", message: "expired" } };
            })
            .install();

        const loaded = await requestAvatarSource(request({ version: "v401" }));
        expect(loaded?.url).toBe("blob:avatar-1");
        const calls = server.callsFor("GET", "/avatar");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.headers.authorization).toBe("Bearer poph_test_token");
        expect(calls[1]?.headers.authorization).toBe("Bearer poph_renewed_token");
    });

    it("treats a missing Cache-Control as immediately expired without tight loops", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: null, etag: '"v1"' }))
            .install();
        const loaded = await requestAvatarSource(request());
        expect(loaded?.url).toBe("blob:avatar-1");
        expect(loaded?.expiresAt).toBe(Date.now());
        expect(peekAvatarSource(request())).toBeNull();
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
    });
});
