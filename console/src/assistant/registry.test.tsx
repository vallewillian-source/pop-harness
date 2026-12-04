import type { ReactNode } from "react";
import { act, fireEvent, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
    AffordanceProvider,
    AffordanceRegistry,
    useAffordance,
    useAffordanceRegistry,
    useAssistantPaused,
} from "./registry";

function wrapper({ children }: { children: ReactNode }) {
    return <AffordanceProvider>{children}</AffordanceProvider>;
}

describe("AffordanceRegistry", () => {
    it("registers on mount and unregisters on unmount", () => {
        const { result, unmount } = renderHook(
            () => {
                const registry = useAffordanceRegistry();
                useAffordance({
                    id: "name",
                    kind: "text",
                    label: "Name",
                    value: "Bia",
                    enabled: true,
                });
                return registry;
            },
            { wrapper },
        );

        expect(result.current.has("name")).toBe(true);
        expect(result.current.get("name")?.value).toBe("Bia");

        unmount();
        expect(result.current.has("name")).toBe(false);
    });

    it("keeps the registration in visual order while values change", () => {
        const registry = new AffordanceRegistry();
        registry.register({ id: "first", kind: "text", label: "First", value: "a" });
        registry.register({ id: "second", kind: "text", label: "Second", value: "b" });

        registry.update("first", { value: "changed" });

        expect(registry.all().map((entry) => entry.id)).toEqual(["first", "second"]);
        expect(registry.get("first")?.value).toBe("changed");
    });

    it("refuses a duplicate id in a development build", () => {
        const registry = new AffordanceRegistry();
        registry.register({ id: "save", kind: "commit", label: "Save" });

        expect(() => registry.register({ id: "save", kind: "button", label: "Save" })).toThrow(
            /Duplicate affordance id/,
        );
    });

    it("only unregisters the owner that registered the id", () => {
        const registry = new AffordanceRegistry();
        const owner = Symbol("owner");
        registry.register({ id: "name", kind: "text", label: "Name" }, owner);

        registry.unregister("name", Symbol("other"));
        expect(registry.has("name")).toBe(true);

        registry.unregister("name", owner);
        expect(registry.has("name")).toBe(false);
    });
});

describe("useAssistantPaused", () => {
    it("pauses on real keyboard and pointer input and resumes on demand", () => {
        const { result } = renderHook(() => useAssistantPaused(), { wrapper });

        expect(result.current.paused).toBe(false);

        act(() => {
            fireEvent.keyDown(document, { key: "a" });
        });
        expect(result.current.paused).toBe(true);

        act(() => {
            result.current.resume();
        });
        expect(result.current.paused).toBe(false);

        act(() => {
            fireEvent.pointerDown(document.body);
        });
        expect(result.current.paused).toBe(true);

        act(() => {
            result.current.setPaused(false);
        });
        expect(result.current.paused).toBe(false);
    });
});
