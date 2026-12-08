import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LOADING_PLACEHOLDER_DELAY_MS, useDelayedVisible } from "./useDelayedVisible";

describe("useDelayedVisible", () => {
    beforeEach(() => {
        vi.useFakeTimers();
    });
    afterEach(() => {
        vi.useRealTimers();
    });

    it("stays hidden until the delay has passed", () => {
        const { result } = renderHook(() => useDelayedVisible());
        expect(result.current).toBe(false);
        act(() => {
            vi.advanceTimersByTime(LOADING_PLACEHOLDER_DELAY_MS - 1);
        });
        expect(result.current).toBe(false);
        act(() => {
            vi.advanceTimersByTime(1);
        });
        expect(result.current).toBe(true);
    });

    it("never turns visible when unmounted before the delay", () => {
        const { unmount } = renderHook(() => useDelayedVisible());
        unmount();
        expect(vi.getTimerCount()).toBe(0);
    });

    it("is visible at once without a delay", () => {
        const { result } = renderHook(() => useDelayedVisible(0));
        expect(result.current).toBe(true);
    });
});
