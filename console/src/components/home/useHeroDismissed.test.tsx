import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";

const session = vi.hoisted(() => ({
    userId: "user:ana" as string | null,
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: session.userId === null ? null : { user: { id: session.userId } },
    }),
}));

import { heroDismissedKey, useHeroDismissed } from "./useHeroDismissed";

describe("useHeroDismissed", () => {
    beforeEach(() => {
        window.localStorage.clear();
        session.userId = "user:ana";
    });

    it("stores the dismissal under the user and org key", () => {
        const { result } = renderHook(() => useHeroDismissed("org_1"));

        expect(result.current.dismissed).toBe(false);
        act(() => result.current.dismiss());

        expect(result.current.dismissed).toBe(true);
        expect(window.localStorage.getItem("poph-console.hero-dismissed.user:ana.org_1")).toBe(
            "true",
        );
        expect(heroDismissedKey("user:ana", "org_1")).toBe(
            "poph-console.hero-dismissed.user:ana.org_1",
        );
    });

    it("reads the stored value back on a new mount", () => {
        window.localStorage.setItem("poph-console.hero-dismissed.user:ana.org_1", "true");
        const { result } = renderHook(() => useHeroDismissed("org_1"));
        expect(result.current.dismissed).toBe(true);
    });

    it("keeps the token session key apart from a human user", () => {
        session.userId = null;
        const { result } = renderHook(() => useHeroDismissed("org_1"));

        act(() => result.current.dismiss());
        expect(window.localStorage.getItem("poph-console.hero-dismissed.token.org_1")).toBe("true");
        expect(window.localStorage.getItem("poph-console.hero-dismissed.user:ana.org_1")).toBeNull();
    });
});
