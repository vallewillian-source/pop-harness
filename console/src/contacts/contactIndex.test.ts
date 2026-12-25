import { describe, expect, it } from "vitest";
import {
    buildContactIndex,
    clampItemOffset,
    pageOffsetForItem,
    pagesForItemRange,
    rowAtY,
    sectionAtY,
    sectionForItemOffset,
    sectionForLetter,
    sectionYForItemOffset,
    stickyHeaderAtY,
    yForLetter,
    type ContactLetterRef,
} from "./contactIndex";

const metrics = { rowHeight: 56, sectionHeight: 28 };

function fictionalLetters(total: number): ContactLetterRef[] {
    const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#".split("");
    const base = Math.floor(total / letters.length);
    let rest = total - base * letters.length;
    const result: ContactLetterRef[] = [];
    let offset = 0;
    for (const letter of letters) {
        const count = base + (rest > 0 ? 1 : 0);
        if (rest > 0) rest -= 1;
        result.push({ letter, count, offset });
        offset += count;
    }
    return result;
}

describe("buildContactIndex", () => {
    it("positions every letter and row for 10,000 fictional items", () => {
        const index = buildContactIndex(fictionalLetters(10_000), metrics);
        expect(index.totalItems).toBe(10_000);
        expect(index.sections).toHaveLength(27);
        expect(index.totalHeight).toBe(27 * 28 + 10_000 * 56);

        const first = index.sections[0];
        expect(first).toMatchObject({ letter: "A", itemOffset: 0, yOffset: 0 });
        const lastSection = index.sections[index.sections.length - 1];
        expect(lastSection?.letter).toBe("#");
        expect((lastSection?.itemOffset ?? 0) + (lastSection?.count ?? 0)).toBe(10_000);

        for (const section of index.sections) {
            expect(sectionYForItemOffset(index, section.itemOffset)).toBe(section.yOffset + 28);
            expect(sectionYForItemOffset(index, section.itemOffset + section.count - 1)).toBe(
                section.yOffset + 28 + (section.count - 1) * 56,
            );
        }
    });

    it("drops empty letters and keeps their neighbours adjacent", () => {
        const index = buildContactIndex(
            [
                { letter: "A", count: 2, offset: 0 },
                { letter: "B", count: 0, offset: 2 },
                { letter: "C", count: 1, offset: 2 },
            ],
            metrics,
        );
        expect(index.sections.map((section) => section.letter)).toEqual(["A", "C"]);
        expect(index.totalItems).toBe(3);
        expect(yForLetter(index, "B")).toBeNull();
        expect(sectionForLetter(index, "B")).toBeNull();
        expect(sectionForItemOffset(index, 2)?.letter).toBe("C");
        expect(sectionYForItemOffset(index, 2)).toBe(28 + 2 * 56 + 28);
    });

    it("handles an empty letter list", () => {
        const index = buildContactIndex([], metrics);
        expect(index.sections).toEqual([]);
        expect(index.totalItems).toBe(0);
        expect(index.totalHeight).toBe(0);
        expect(sectionAtY(index, 0)).toBeNull();
        expect(rowAtY(index, 0)).toBeNull();
        expect(stickyHeaderAtY(index, 0)).toBeNull();
        expect(clampItemOffset(index, 42)).toBe(0);
    });

    it("orders out-of-order letters by the server offset", () => {
        const index = buildContactIndex(
            [
                { letter: "C", count: 1, offset: 3 },
                { letter: "A", count: 2, offset: 0 },
                { letter: "#", count: 1, offset: 4 },
                { letter: "B", count: 1, offset: 2 },
            ],
            metrics,
        );
        expect(index.sections.map((section) => section.letter)).toEqual(["A", "B", "C", "#"]);
        expect(sectionForItemOffset(index, 0)?.letter).toBe("A");
        expect(sectionForItemOffset(index, 2)?.letter).toBe("B");
        expect(sectionForItemOffset(index, 4)?.letter).toBe("#");
        expect(sectionForItemOffset(index, 5)).toBeNull();
        expect(sectionForItemOffset(index, -1)).toBeNull();
    });

    it("clamps item offsets to the loaded range", () => {
        const index = buildContactIndex([{ letter: "A", count: 3, offset: 0 }], metrics);
        expect(clampItemOffset(index, -4)).toBe(0);
        expect(clampItemOffset(index, 2)).toBe(2);
        expect(clampItemOffset(index, 99)).toBe(2);
    });
});

describe("positions from scroll height", () => {
    const index = buildContactIndex(
        [
            { letter: "A", count: 2, offset: 0 },
            { letter: "B", count: 1, offset: 2 },
        ],
        metrics,
    );

    it("reports the header and the row under a Y position", () => {
        expect(rowAtY(index, 0)).toMatchObject({ kind: "header", letter: "A" });
        expect(rowAtY(index, 27)).toMatchObject({ kind: "header", letter: "A" });
        expect(rowAtY(index, 28)).toMatchObject({ kind: "row", letter: "A", itemOffset: 0 });
        expect(rowAtY(index, 28 + 56)).toMatchObject({ kind: "row", letter: "A", itemOffset: 1 });
        expect(rowAtY(index, 28 + 2 * 56)).toMatchObject({ kind: "header", letter: "B" });
        expect(rowAtY(index, 28 + 2 * 56 + 28)).toMatchObject({ kind: "row", letter: "B", itemOffset: 2 });
        expect(rowAtY(index, -1)).toBeNull();
        expect(rowAtY(index, index.totalHeight)).toBeNull();
    });

    it("sticks the current letter and pushes it when the next header arrives", () => {
        expect(stickyHeaderAtY(index, 0)).toMatchObject({ letter: "A", pushY: 0 });
        const nextHeaderY = 28 + 2 * 56;
        expect(stickyHeaderAtY(index, nextHeaderY - 10)).toMatchObject({ letter: "A", pushY: -18 });
        expect(stickyHeaderAtY(index, nextHeaderY)).toMatchObject({ letter: "B", pushY: 0 });
        expect(sectionAtY(index, nextHeaderY - 1)?.letter).toBe("A");
        expect(sectionAtY(index, nextHeaderY)?.letter).toBe("B");
    });

    it("gives the scroll target of a letter", () => {
        expect(yForLetter(index, "A")).toBe(0);
        expect(yForLetter(index, "B")).toBe(28 + 2 * 56);
        expect(yForLetter(index, "Z")).toBeNull();
    });
});

describe("pages", () => {
    it("maps an item to its page offset", () => {
        expect(pageOffsetForItem(0, 100)).toBe(0);
        expect(pageOffsetForItem(99, 100)).toBe(0);
        expect(pageOffsetForItem(100, 100)).toBe(100);
        expect(pageOffsetForItem(250, 100)).toBe(200);
        expect(pageOffsetForItem(-3, 100)).toBe(0);
    });

    it("lists every page covering a visible range, including unloaded pages after a jump", () => {
        expect(pagesForItemRange(0, 1, 100)).toEqual([0]);
        expect(pagesForItemRange(90, 210, 100)).toEqual([0, 100, 200]);
        expect(pagesForItemRange(9_950, 10_000, 100)).toEqual([9_900]);
        expect(pagesForItemRange(50, 50, 100)).toEqual([]);
        expect(pagesForItemRange(-10, 5, 100)).toEqual([0]);
    });
});
