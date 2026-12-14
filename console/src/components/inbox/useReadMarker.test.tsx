import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook, waitFor } from "@testing-library/react";

const mocks = vi.hoisted(() => ({
    mark: vi.fn(),
    internal: vi.fn(),
}));

vi.mock("../../api/inbox", () => ({
    markConversationRead: (...args: unknown[]) => mocks.mark(...args),
}));

vi.mock("../../api/internalChat", () => ({
    markInternalRead: (...args: unknown[]) => mocks.internal(...args),
}));

import { useInternalReadMarker, useReadMarker } from "./useReadMarker";

const flush = async () => {
    await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
    });
};

beforeEach(() => {
    mocks.mark.mockReset();
    mocks.internal.mockReset();
});

afterEach(() => {
    vi.useRealTimers();
});

describe("useReadMarker", () => {
    it("marks the newest shown message only while the tab is visible", async () => {
        let visibility: DocumentVisibilityState = "hidden";
        const original = Object.getOwnPropertyDescriptor(Document.prototype, "visibilityState");
        Object.defineProperty(document, "visibilityState", {
            configurable: true,
            get: () => visibility,
        });
        try {
            mocks.mark.mockResolvedValue({});
            renderHook(() =>
                useReadMarker({
                    orgId: "org_1",
                    conversationId: "conv_1",
                    targetId: "msg_001",
                    ready: true,
                    enabled: true,
                }),
            );
            await flush();
            expect(mocks.mark).not.toHaveBeenCalled();

            visibility = "visible";
            act(() => {
                document.dispatchEvent(new Event("visibilitychange"));
            });
            await flush();
            expect(mocks.mark).toHaveBeenCalledWith("org_1", "conv_1", "msg_001");
        } finally {
            if (original === undefined) {
                delete (document as unknown as Record<string, unknown>).visibilityState;
            } else {
                Object.defineProperty(document, "visibilityState", original);
            }
        }
    });

    it("does not mark when the history failed to load or the hook is disabled", async () => {
        mocks.mark.mockResolvedValue({});
        renderHook(() =>
            useReadMarker({
                orgId: "org_1",
                conversationId: "conv_1",
                targetId: "msg_001",
                ready: false,
                enabled: true,
            }),
        );
        await flush();
        renderHook(() =>
            useReadMarker({
                orgId: "org_1",
                conversationId: "conv_1",
                targetId: "msg_001",
                ready: true,
                enabled: false,
            }),
        );
        await flush();
        expect(mocks.mark).not.toHaveBeenCalled();
    });

    it("marks again when a new message arrives while the conversation is open", async () => {
        mocks.mark.mockResolvedValue({});
        const { rerender } = renderHook(
            ({ target }: { target: string }) =>
                useReadMarker({
                    orgId: "org_1",
                    conversationId: "conv_1",
                    targetId: target,
                    ready: true,
                    enabled: true,
                }),
            { initialProps: { target: "msg_001" } },
        );
        await waitFor(() => expect(mocks.mark).toHaveBeenCalledWith("org_1", "conv_1", "msg_001"));

        rerender({ target: "msg_002" });
        await waitFor(() => expect(mocks.mark).toHaveBeenCalledWith("org_1", "conv_1", "msg_002"));

        rerender({ target: "msg_001" });
        await flush();
        expect(mocks.mark).toHaveBeenCalledTimes(2);
    });

    it("keeps the badge on failure and retries at most three timed attempts plus focus", async () => {
        vi.useFakeTimers();
        mocks.mark.mockRejectedValue(new Error("offline"));
        const onMarked = vi.fn();
        const { result } = renderHook(() =>
            useReadMarker({
                orgId: "org_1",
                conversationId: "conv_1",
                targetId: "msg_001",
                ready: true,
                enabled: true,
                onMarked,
            }),
        );
        await flush();
        expect(mocks.mark).toHaveBeenCalledTimes(1);
        expect(onMarked).not.toHaveBeenCalled();
        expect(result.current.error).toBe(true);

        await act(async () => {
            await vi.advanceTimersByTimeAsync(1500);
        });
        expect(mocks.mark).toHaveBeenCalledTimes(2);
        await act(async () => {
            await vi.advanceTimersByTimeAsync(3000);
        });
        expect(mocks.mark).toHaveBeenCalledTimes(3);
        await act(async () => {
            await vi.advanceTimersByTimeAsync(6000);
        });
        expect(mocks.mark).toHaveBeenCalledTimes(4);
        await act(async () => {
            await vi.advanceTimersByTimeAsync(60_000);
        });
        expect(mocks.mark).toHaveBeenCalledTimes(4);

        await act(async () => {
            window.dispatchEvent(new Event("focus"));
            await Promise.resolve();
        });
        expect(mocks.mark).toHaveBeenCalledTimes(5);
        expect(onMarked).not.toHaveBeenCalled();
    });

    it("recovers on a later attempt and reports the marker", async () => {
        vi.useFakeTimers();
        mocks.mark.mockRejectedValueOnce(new Error("offline")).mockResolvedValue({});
        const onMarked = vi.fn();
        renderHook(() =>
            useReadMarker({
                orgId: "org_1",
                conversationId: "conv_1",
                targetId: "msg_001",
                ready: true,
                enabled: true,
                onMarked,
            }),
        );
        await flush();
        expect(onMarked).not.toHaveBeenCalled();
        await act(async () => {
            await vi.advanceTimersByTimeAsync(1500);
        });
        expect(onMarked).toHaveBeenCalledTimes(1);
    });

    it("marks only the conversation that stayed open during fast switching", async () => {
        const pending = new Map<string, (value: unknown) => void>();
        mocks.mark.mockImplementation(
            (_org: string, conversationId: string) =>
                new Promise((resolve) => {
                    pending.set(conversationId, resolve);
                }),
        );
        const onMarked = vi.fn();
        const { rerender } = renderHook(
            ({ id, target }: { id: string; target: string }) =>
                useReadMarker({
                    orgId: "org_1",
                    conversationId: id,
                    targetId: target,
                    ready: true,
                    enabled: true,
                    onMarked,
                }),
            { initialProps: { id: "conv_a", target: "msg_a" } },
        );
        await flush();
        expect(pending.has("conv_a")).toBe(true);

        rerender({ id: "conv_b", target: "msg_b" });
        await flush();
        expect(pending.has("conv_b")).toBe(true);

        await act(async () => {
            pending.get("conv_b")?.(undefined);
        });
        expect(onMarked).toHaveBeenCalledTimes(1);
        await act(async () => {
            pending.get("conv_a")?.(undefined);
            await Promise.resolve();
        });
        expect(onMarked).toHaveBeenCalledTimes(1);
    });

    it("uses the internal chat read route for internal conversations", async () => {
        mocks.internal.mockResolvedValue({});
        renderHook(() =>
            useInternalReadMarker({
                orgId: "org_1",
                conversationId: "conv_internal",
                targetId: "msg_009",
                ready: true,
                enabled: true,
            }),
        );
        await waitFor(() =>
            expect(mocks.internal).toHaveBeenCalledWith("org_1", "conv_internal", "msg_009"),
        );
    });
});
