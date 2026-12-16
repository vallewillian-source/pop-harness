import { describe, expect, it } from "vitest";
import { placeReactionBar } from "./placement";

const BAR = { width: 248, height: 44 };
const DESKTOP = { width: 1440, height: 900 };
const MOBILE = { width: 390, height: 844 };

describe("placeReactionBar", () => {
    it("anchors a left-side message at its left edge above the anchor on desktop", () => {
        const placement = placeReactionBar(
            { left: 120, top: 400, right: 420, bottom: 460 },
            BAR,
            DESKTOP,
            "start",
        );
        expect(placement).toEqual({ left: 120, top: 400 - 44 - 8, side: "above" });
    });

    it("anchors a right-side message at its right edge above the anchor on desktop", () => {
        const placement = placeReactionBar(
            { left: 900, top: 400, right: 1320, bottom: 460 },
            BAR,
            DESKTOP,
            "end",
        );
        expect(placement).toEqual({ left: 1320 - 248, top: 400 - 44 - 8, side: "above" });
    });

    it("clamps a left message at the mobile left edge inside the viewport", () => {
        const placement = placeReactionBar(
            { left: 0, top: 400, right: 260, bottom: 460 },
            BAR,
            MOBILE,
            "start",
        );
        expect(placement.left).toBe(8);
        expect(placement.left + BAR.width).toBeLessThanOrEqual(MOBILE.width - 8);
    });

    it("clamps a right message at the mobile right edge inside the viewport", () => {
        const placement = placeReactionBar(
            { left: 130, top: 400, right: 390, bottom: 460 },
            BAR,
            MOBILE,
            "end",
        );
        expect(placement.left).toBe(MOBILE.width - BAR.width - 8);
        expect(placement.left + BAR.width).toBeLessThanOrEqual(MOBILE.width - 8);
    });

    it("shifts a wide bar right instead of overflowing when a left anchor is near the edge", () => {
        const placement = placeReactionBar(
            { left: 200, top: 400, right: 320, bottom: 460 },
            { width: 320, height: 44 },
            MOBILE,
            "start",
        );
        expect(placement.left).toBe(MOBILE.width - 320 - 8);
    });

    it("flips below the anchor when there is no room above near the top", () => {
        const placement = placeReactionBar(
            { left: 120, top: 30, right: 420, bottom: 90 },
            BAR,
            DESKTOP,
            "start",
        );
        expect(placement.side).toBe("below");
        expect(placement.top).toBe(90 + 8);
    });

    it("clamps the flipped bar inside the viewport bottom when both sides are tight", () => {
        const placement = placeReactionBar(
            { left: 120, top: 40, right: 420, bottom: 884 },
            { width: 248, height: 300 },
            { width: 1440, height: 900 },
            "start",
        );
        expect(placement.top).toBe(900 - 300 - 8);
        expect(placement.top + 300).toBeLessThanOrEqual(900 - 8);
    });

    it("pins an oversized bar to the gutter instead of a negative offset", () => {
        const placement = placeReactionBar(
            { left: 120, top: 400, right: 420, bottom: 460 },
            { width: 500, height: 44 },
            MOBILE,
            "end",
        );
        expect(placement.left).toBe(8);
    });
});
