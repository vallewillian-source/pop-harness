import { render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { claimLive, releaseLive } from "./live";
import { Mascot } from "./Mascot";
import { MascotIcon } from "./MascotIcon";

afterEach(() => vi.unstubAllGlobals());

describe("MascotIcon", () => {
    it("is decorative without a label and an image with one", () => {
        const { container, rerender } = render(<MascotIcon size={16} />);
        expect(container.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
        rerender(<MascotIcon size={16} label="POP Bot" />);
        expect(screen.getByRole("img", { name: "POP Bot" })).toBeInTheDocument();
    });

    it("draws bigger features at small sizes", () => {
        const eye = (size: number) => {
            const { container, unmount } = render(<MascotIcon size={size} />);
            const radius = Number(container.querySelector("circle")?.getAttribute("r"));
            unmount();
            return radius;
        };
        expect(eye(16)).toBeGreaterThan(eye(24));
        expect(eye(24)).toBeGreaterThan(eye(64));
    });
});

describe("Mascot", () => {
    it("stays a plain icon up to 28 px", async () => {
        const { container } = render(<Mascot size={28} state="thinking" />);
        await new Promise((resolve) => setTimeout(resolve, 20));
        expect(container.querySelectorAll("svg")).toHaveLength(1);
        expect(container.querySelector("circle")).not.toBeNull();
    });

    it("shows the still figure at once and then the live rig", async () => {
        const { container } = render(<Mascot size={64} label="POP Bot" />);
        expect(container.querySelector("circle")).not.toBeNull();
        await waitFor(() => expect(container.querySelector("circle")).toBeNull());
        expect(container.querySelectorAll("svg")).toHaveLength(1);
        expect(screen.getByRole("img", { name: "POP Bot" })).toBeInTheDocument();
    });

    it("keeps only the newest instance alive and gives life back when it leaves", async () => {
        const still = (node: HTMLElement) => node.querySelector("circle") !== null;
        const first = render(<Mascot size={64} />);
        await waitFor(() => expect(still(first.container)).toBe(false));
        const second = render(<Mascot size={64} />);
        await waitFor(() => expect(still(second.container)).toBe(false));
        expect(still(first.container)).toBe(true);
        second.unmount();
        await waitFor(() => expect(still(first.container)).toBe(false));
    });

    it("does not start while it is off the screen", async () => {
        let report: ((entries: { isIntersecting: boolean }[]) => void) | null = null;
        vi.stubGlobal(
            "IntersectionObserver",
            class {
                constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
                    report = callback;
                }
                observe() {}
                disconnect() {}
            },
        );
        const { container } = render(<Mascot size={64} />);
        await new Promise((resolve) => setTimeout(resolve, 30));
        expect(container.querySelector("circle")).not.toBeNull();
        (report as unknown as (entries: { isIntersecting: boolean }[]) => void)([{ isIntersecting: true }]);
        await waitFor(() => expect(container.querySelector("circle")).toBeNull());
    });
});

describe("live seat", () => {
    it("belongs to one holder at a time", () => {
        const log: string[] = [];
        const seat = (name: string) => ({ grant: (live: boolean) => void log.push(`${name}:${live}`) });
        const a = seat("a");
        const b = seat("b");
        claimLive(a);
        claimLive(b);
        releaseLive(a);
        releaseLive(b);
        expect(log).toEqual(["a:true", "a:false", "b:true", "b:false"]);
    });
});
