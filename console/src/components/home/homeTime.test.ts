import { afterEach, describe, expect, it } from "vitest";
import { setLocale } from "../../i18n";
import { pageDateParts } from "./homeTime";

afterEach(() => setLocale("en-US"));

describe("pageDateParts", () => {
    it("splits the weekday and the day in English", () => {
        setLocale("en-US");

        expect(pageDateParts(new Date(2026, 11, 7, 12))).toEqual({
            weekday: "Monday",
            day: "December 7",
        });
    });

    it("capitalizes the weekday and drops the -feira suffix in Portuguese", () => {
        setLocale("pt-BR");

        expect(pageDateParts(new Date(2026, 11, 4, 12))).toEqual({
            weekday: "Sexta",
            day: "4 de dezembro",
        });
    });
});
