import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useId } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as engine from "./engine";
import { claimLive, releaseLive } from "./live";
import { Mascot } from "./Mascot";
import { MascotIcon } from "./MascotIcon";

afterEach(() => vi.unstubAllGlobals());

describe("MascotIcon", () => {
    it("is decorative without a label and an image with one", () => {
        const { container, rerender } = render(<MascotIcon size={16} />);
        expect(container.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
        rerender(<MascotIcon size={16} label="Mascot" />);
        expect(screen.getByRole("img", { name: "Mascot" })).toBeInTheDocument();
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

describe("gradient of the body", () => {
    const gradient = (node: HTMLElement) => node.querySelector("linearGradient")?.id ?? "";

    it("does not share its id with another tree that starts counting from the same place", () => {
        const Stranger = () => <i id={useId()} />;
        const stranger = render(<Stranger />).container.querySelector("i")?.id ?? "";
        const icon = render(<MascotIcon size={22} />).container;
        expect(stranger).not.toBe("");
        expect(gradient(icon)).toMatch(/^mascot-icon-./);
        expect(gradient(icon)).not.toBe(stranger);
        expect(icon.querySelector("path")).toHaveAttribute("fill", `url(#${gradient(icon)})`);
    });

    it("tells the icon from the still figure", () => {
        const icon = render(<MascotIcon size={22} />).container;
        const figure = render(<Mascot size={64} active={false} />).container;
        expect(gradient(figure)).toMatch(/^mascot-figure-./);
        expect(gradient(figure)).not.toBe(gradient(icon));
        expect(figure.querySelector("path")).toHaveAttribute("fill", `url(#${gradient(figure)})`);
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
        const { container } = render(<Mascot size={64} label="Mascot" />);
        expect(container.querySelector("circle")).not.toBeNull();
        await waitFor(() => expect(container.querySelector("circle")).toBeNull());
        expect(container.querySelector("svg")).toBeNull();
        expect(container.querySelector("canvas")).toBeVisible();
        expect(screen.getByRole("img", { name: "Mascot" })).toBeInTheDocument();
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

describe("Mascot in the panel", () => {
    const handle = () => ({
        request: vi.fn(),
        topic: vi.fn(),
        cues: vi.fn(),
        look: vi.fn(),
        press: vi.fn(),
        stir: vi.fn(),
        run: vi.fn(),
        destroy: vi.fn(),
    });
    afterEach(() => vi.restoreAllMocks());

    it("hides the still figure while it waits to slide in", async () => {
        const { container } = render(<Mascot size={64} greet />);
        expect(container.querySelector("svg")).toHaveStyle({ visibility: "hidden" });
        await waitFor(() => expect(container.querySelector("circle")).toBeNull());
    });

    it("shows the still figure when the live rig cannot load", async () => {
        vi.spyOn(engine, "mountMascot").mockRejectedValue(new Error("offline"));
        const { container } = render(<Mascot size={64} greet />);
        await waitFor(() => expect(container.querySelector("svg")).not.toHaveStyle({ visibility: "hidden" }));
        expect(container.querySelector("circle")).not.toBeNull();
    });

    it("plays each moment once, looks at the pointer and answers a poke", async () => {
        const fake = handle();
        vi.spyOn(engine, "mountMascot").mockResolvedValue(fake);
        const { container, rerender } = render(<Mascot size={64} playful />);
        await waitFor(() => expect(fake.run).toHaveBeenCalledWith(true));
        rerender(<Mascot size={64} playful moment={{ state: "done", id: 1 }} />);
        rerender(<Mascot size={64} playful moment={{ state: "done", id: 1 }} state="thinking" />);
        expect(fake.request.mock.calls.filter(([state]) => state === "done")).toHaveLength(1);
        const seat = container.querySelector(".mascot-seat") as HTMLElement;
        fireEvent.pointerEnter(seat);
        expect(fake.look).toHaveBeenCalled();
        expect(fake.request).toHaveBeenLastCalledWith("noticed");
        fireEvent.pointerDown(seat);
        expect(fake.press).toHaveBeenCalledTimes(1);
    });

    it("notices use of the area around it", async () => {
        const fake = handle();
        vi.spyOn(engine, "mountMascot").mockResolvedValue(fake);
        const { container } = render(
            <div className="room">
                <input />
                <Mascot size={64} area=".room" />
            </div>,
        );
        await waitFor(() => expect(container.querySelector("circle")).toBeNull());
        const type = (key: string) => fireEvent.keyDown(container.querySelector("input") as HTMLElement, { key });
        await waitFor(() => {
            type("a");
            expect(fake.stir).toHaveBeenCalled();
        });
        type("b");
        expect(fake.stir).toHaveBeenCalledTimes(1);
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
