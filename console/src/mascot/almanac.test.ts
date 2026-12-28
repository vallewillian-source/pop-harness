import { describe, expect, it } from "vitest";
import { cuesAt, easterOf } from "./almanac";

const at = (year: number, month: number, day: number, hour = 12) => new Date(year, month - 1, day, hour);

describe("almanac", () => {
    it.each([
        [2024, 3, 31],
        [2025, 4, 20],
        [2026, 4, 5],
        [2027, 3, 28],
        [2038, 4, 25],
    ])("finds Easter of %i", (year, month, day) => {
        expect(easterOf(year)).toEqual(new Date(year, month - 1, day));
    });

    it.each([
        [at(2026, 12, 31), "new-year"],
        [at(2027, 1, 1), "new-year"],
        [at(2026, 2, 14), "carnival"],
        [at(2026, 2, 17), "carnival"],
        [at(2026, 4, 5), "easter"],
        [at(2026, 6, 24), "june"],
        [at(2026, 9, 15), "customer"],
        [at(2026, 10, 12), "children"],
        [at(2026, 10, 31), "halloween"],
        [at(2026, 12, 25), "christmas"],
    ])("names %s", (date, cue) => {
        expect(cuesAt(date, "pt-BR")).toEqual([cue]);
    });

    it("leaves an ordinary day alone", () => {
        for (const date of [at(2026, 2, 13), at(2026, 2, 18), at(2026, 4, 6), at(2026, 7, 3)]) {
            expect(cuesAt(date, "pt-BR")).toEqual([]);
        }
    });

    it("keeps the Brazilian dates for pt-BR", () => {
        for (const date of [at(2026, 2, 17), at(2026, 6, 24), at(2026, 9, 15), at(2026, 10, 12)]) {
            expect(cuesAt(date, "en-US")).toEqual([]);
        }
        expect(cuesAt(at(2026, 12, 25), "en-US")).toEqual(["christmas"]);
    });

    it("knows the early hours", () => {
        expect(cuesAt(at(2026, 7, 3, 2), "en-US")).toEqual(["night"]);
        expect(cuesAt(at(2026, 7, 3, 6), "en-US")).toEqual(["morning"]);
        expect(cuesAt(at(2026, 7, 3, 9), "en-US")).toEqual([]);
        expect(cuesAt(at(2026, 12, 25, 6), "en-US")).toEqual(["christmas", "morning"]);
    });
});
