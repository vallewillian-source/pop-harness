import { afterEach, describe, expect, it, vi } from "vitest";
import { Painter, parseTransform } from "./canvas";
import { CLIPS } from "./lab/clips";
import { Player } from "./player";
import { Rig } from "./rig";

const near = (actual: readonly number[], expected: readonly number[]) =>
    actual.forEach((value, index) => expect(value).toBeCloseTo(expected[index] as number, 6));

function fakeContext() {
    const fills: string[] = [];
    const context = new Proxy(
        { fills, fillStyle: "", getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }), createLinearGradient: () => ({ addColorStop: vi.fn() }) } as Record<string, unknown>,
        {
            get: (target, name: string) => {
                if (name === "fill") return () => fills.push(String(target["fillStyle"]));
                return name in target ? target[name] : () => undefined;
            },
        },
    );
    return { context, fills };
}

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    document.documentElement.removeAttribute("data-theme");
});

describe("parseTransform", () => {
    it("applies each step in order", () => {
        near(parseTransform("translate(10 20) scale(2)"), [2, 0, 0, 2, 10, 20]);
        near(parseTransform("rotate(90)"), [0, 1, -1, 0, 0, 0]);
        near(parseTransform("rotate(90 10 0)"), [0, 1, -1, 0, 10, -10]);
        near(parseTransform("matrix(1 2 3 4 5 6)"), [1, 2, 3, 4, 5, 6]);
    });
});

describe("Painter", () => {
    it("draws the sheet and paints again when the theme changes", async () => {
        const { context, fills } = fakeContext();
        vi.stubGlobal("CanvasRenderingContext2D", class {});
        vi.stubGlobal(
            "Path2D",
            class {
                arc() {}
                ellipse() {}
                roundRect() {}
            },
        );
        vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as RenderingContext);
        const sheet = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        const canvas = document.createElement("canvas");
        const restyled = vi.fn();
        const painter = new Painter(canvas, sheet, 40, restyled);
        const player = new Player(new Rig(sheet, 40));
        for (const clip of CLIPS) {
            player.play(clip);
            player.advance(900);
            painter.paint();
        }
        expect(fills.length).toBeGreaterThan(CLIPS.length * 2);
        document.documentElement.dataset["theme"] = "light";
        await vi.waitFor(() => expect(restyled).toHaveBeenCalledTimes(1));
        painter.destroy();
        document.documentElement.dataset["theme"] = "dark";
        await Promise.resolve();
        expect(restyled).toHaveBeenCalledTimes(1);
    });
});
