import { act, fireEvent, render, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SofaAvatar } from "@sofacoding/sofa-ui";
import { avatarCacheSize, clearAvatarCache } from "../api/avatars";
import { setToken } from "../api/client";
import { useAvatarSource } from "./useAvatarSource";
import { FakeServer } from "../testing/server";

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

function avatarResponse(options: {
    status?: number;
    maxAge?: number;
    etag?: string;
    body?: string;
} = {}) {
    const status = options.status ?? 200;
    return {
        status,
        ...(status === 200 ? { text: options.body ?? "image-bytes" } : {}),
        headers: {
            ...(options.maxAge === undefined
                ? {}
                : { "cache-control": `private, max-age=${options.maxAge}` }),
            ...(options.etag === undefined ? {} : { etag: options.etag }),
        },
        ...(status === 404
            ? { body: { code: "avatar_unavailable", message: "no avatar", details: null } }
            : {}),
    };
}

function fakeResponse(status: number, headers: Record<string, string>, text = ""): Response {
    return {
        status,
        ok: status >= 200 && status < 300,
        headers: new Headers(headers),
        text: async () => text,
        json: async () => JSON.parse(text),
        blob: async () => new Blob([text]),
        arrayBuffer: async () => new TextEncoder().encode(text).buffer,
    } as unknown as Response;
}

function Probe({
    version,
    orgId = "org_1",
    conversationId = "conv_1",
    kind = "contact",
}: {
    version: string | null;
    orgId?: string;
    conversationId?: string;
    kind?: "contact" | "account";
}) {
    const src = useAvatarSource({ orgId, conversationId, kind, version });
    return <span data-testid={`src-${conversationId}-${kind}`}>{src ?? "null"}</span>;
}

function AvatarProbe({ version }: { version: string }) {
    const src = useAvatarSource({
        orgId: "org_1",
        conversationId: "conv_1",
        kind: "contact",
        version,
    });
    return (
        <SofaAvatar
            key={src ?? "initials"}
            className="probe-avatar"
            name="Ana Paula"
            src={src}
            size={32}
        />
    );
}

beforeEach(() => {
    installObjectUrls();
    clearAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    setToken(null);
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

describe("useAvatarSource", () => {
    it("returns null and does not fetch when the version is missing", () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const { result, rerender } = renderHook(
            ({ version }: { version: string | null | undefined }) =>
                useAvatarSource({ orgId: "org_1", conversationId: "conv_1", kind: "contact", version }),
            { initialProps: { version: null as string | null | undefined } },
        );
        expect(result.current).toBeNull();
        rerender({ version: undefined });
        expect(result.current).toBeNull();
        rerender({ version: "" });
        expect(result.current).toBeNull();
        rerender({ version: "   " });
        expect(result.current).toBeNull();
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
        expect(createObjectURL).not.toHaveBeenCalled();
    });

    it("loads a blob URL, swaps it on a version change and clears on null", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", (call) => {
                if (call.url.includes("v=v2")) {
                    return avatarResponse({ maxAge: 60, etag: '"v2"', body: "second" });
                }
                return avatarResponse({ maxAge: 60, etag: '"v1"', body: "first" });
            })
            .install();
        const { result, rerender } = renderHook(
            ({ version }: { version: string | null }) =>
                useAvatarSource({ orgId: "org_1", conversationId: "conv_1", kind: "contact", version }),
            { initialProps: { version: "v1" as string | null } },
        );
        expect(result.current).toBeNull();
        await waitFor(() => expect(result.current).toBe("blob:avatar-1"));

        rerender({ version: "v2" });
        await waitFor(() => expect(result.current).toBe("blob:avatar-2"));
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);

        rerender({ version: null });
        await waitFor(() => expect(result.current).toBeNull());
        expect(server.callsFor("GET", "/avatar")).toHaveLength(2);
    });

    it("loads a contact avatar through the contact route without a conversation", async () => {
        const server = new FakeServer()
            .respond("GET", "/contacts/contact_1/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const { result, rerender } = renderHook(
            ({ version }: { version: string | null }) =>
                useAvatarSource({ orgId: "org_1", contactId: "contact_1", version }),
            { initialProps: { version: "v1" as string | null } },
        );
        await waitFor(() => expect(result.current).toBe("blob:avatar-1"));
        const call = server.callsFor("GET", "/contacts/contact_1/avatar")[0];
        expect(call?.url).toBe("/admin/v1/orgs/org_1/contacts/contact_1/avatar?v=v1");
        expect(call?.url).not.toMatch(/conversations|whatsapp/i);
        expect(call?.headers.authorization).toBe("Bearer poph_test_token");

        rerender({ version: null });
        await waitFor(() => expect(result.current).toBeNull());
        expect(server.callsFor("GET", "/contacts/contact_1/avatar")).toHaveLength(1);
    });

    it("deduplicates 50 parallel hook usages into a single fetch", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const { container } = render(
            <div>
                {Array.from({ length: 50 }, (_, index) => (
                    <Probe key={index} version="v1" />
                ))}
            </div>,
        );
        await waitFor(() => {
            const nodes = Array.from(container.querySelectorAll('[data-testid^="src-"]'));
            expect(nodes).toHaveLength(50);
            expect(nodes.every((node) => node.textContent === "blob:avatar-1")).toBe(true);
        });
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(createObjectURL).toHaveBeenCalledTimes(1);
    });

    it("hides the expired URL and revalidates with ETag from Cache-Control max-age", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        const headers = {
            "cache-control": "private, max-age=60",
            etag: '"v1"',
        };
        const requests: Array<Record<string, string>> = [];
        let release: (() => void) | undefined;
        const fetchMock = vi.fn((_input: RequestInfo | URL, init?: RequestInit) => {
            const normalized: Record<string, string> = {};
            new Headers(init?.headers).forEach((value, key) => {
                normalized[key.toLowerCase()] = value;
            });
            requests.push(normalized);
            if (requests.length === 1) {
                return Promise.resolve(fakeResponse(200, headers, "image-bytes"));
            }
            return new Promise<Response>((resolve) => {
                release = () => resolve(fakeResponse(304, headers));
            });
        });
        vi.stubGlobal("fetch", fetchMock);
        const { result } = renderHook(() =>
            useAvatarSource({
                orgId: "org_1",
                conversationId: "conv_1",
                kind: "contact",
                version: "v1",
            }),
        );
        await act(async () => {
            await Promise.resolve();
            await Promise.resolve();
        });
        expect(result.current).toBe("blob:avatar-1");

        await act(async () => {
            await vi.advanceTimersByTimeAsync(60_000);
        });
        expect(result.current).toBeNull();
        expect(requests).toHaveLength(2);
        expect(requests[1]?.["if-none-match"]).toBe('"v1"');

        await act(async () => {
            release?.();
            await Promise.resolve();
            await Promise.resolve();
        });
        expect(result.current).toBe("blob:avatar-2");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");
    });

    it("clears the source and revokes object URLs when the cache is cleared", async () => {
        new FakeServer()
            .respond("GET", "/avatar", avatarResponse({ maxAge: 60, etag: '"v1"' }))
            .install();
        const { result } = renderHook(() =>
            useAvatarSource({
                orgId: "org_1",
                conversationId: "conv_1",
                kind: "contact",
                version: "v1",
            }),
        );
        await waitFor(() => expect(result.current).toBe("blob:avatar-1"));
        act(() => {
            clearAvatarCache();
        });
        expect(result.current).toBeNull();
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:avatar-1");
        expect(avatarCacheSize()).toBe(0);
    });

    it("keeps the failure memo across hooks and retries after it expires", async () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);
        let attempts = 0;
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => {
                attempts += 1;
                if (attempts === 1) return fakeResponse(404, {}, '{"code":"avatar_unavailable"}');
                return fakeResponse(
                    200,
                    { "cache-control": "private, max-age=60", etag: '"v1"' },
                    "png",
                );
            }),
        );
        const first = renderHook(() =>
            useAvatarSource({
                orgId: "org_1",
                conversationId: "conv_1",
                kind: "contact",
                version: "v1",
            }),
        );
        const second = renderHook(() =>
            useAvatarSource({
                orgId: "org_1",
                conversationId: "conv_1",
                kind: "contact",
                version: "v1",
            }),
        );
        await act(async () => {
            await Promise.resolve();
            await Promise.resolve();
        });
        expect(first.result.current).toBeNull();
        expect(second.result.current).toBeNull();
        expect(attempts).toBe(1);

        await act(async () => {
            await vi.advanceTimersByTimeAsync(5 * 60_000);
        });
        const third = renderHook(() =>
            useAvatarSource({
                orgId: "org_1",
                conversationId: "conv_1",
                kind: "contact",
                version: "v1",
            }),
        );
        await act(async () => {
            await Promise.resolve();
            await Promise.resolve();
        });
        expect(attempts).toBe(2);
        expect(third.result.current).toBe("blob:avatar-1");
    });

    it("resets SofaAvatar error state when the keyed src becomes available", async () => {
        new FakeServer()
            .respond("GET", "/avatar", (call) =>
                call.url.includes("v=v2")
                    ? avatarResponse({ maxAge: 60, etag: '"v2"', body: "second" })
                    : avatarResponse({ maxAge: 60, etag: '"v1"', body: "first" }),
            )
            .install();
        const { container, rerender } = render(<AvatarProbe version="v1" />);
        await waitFor(() => {
            expect(container.querySelector(".probe-avatar img")).not.toBeNull();
        });
        const image = container.querySelector(".probe-avatar img") as HTMLImageElement;
        expect(image.getAttribute("src")).toBe("blob:avatar-1");
        fireEvent.error(image);
        expect(container.querySelector(".probe-avatar img")).toBeNull();
        expect(container.querySelector(".sofa-avatar__initials")?.textContent).toBe("AP");

        rerender(<AvatarProbe version="v2" />);
        await waitFor(() => {
            const next = container.querySelector(".probe-avatar img");
            expect(next).not.toBeNull();
            expect(next?.getAttribute("src")).toBe("blob:avatar-2");
        });
        expect(container.querySelector(".sofa-avatar__initials")).toBeNull();
    });
});
