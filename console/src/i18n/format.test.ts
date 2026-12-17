import { describe, expect, it } from "vitest";
import { formatPhone } from "./format";

describe("formatPhone", () => {
    it.each([
        ["5521973900086", "+55 (21) 97390-0086"],
        ["552132101234", "+55 (21) 3210-1234"],
        ["+5511999999999", "+55 (11) 99999-9999"],
        ["+1 415 555 0100", "+1 (415) 555-0100"],
        ["11988887777", "11988887777"],
        ["447911123456", "+447911123456"],
        ["123@lid", "123@lid"],
        ["120363000000000000@g.us", "120363000000000000@g.us"],
        ["", ""],
        ["abc", "abc"],
        ["  5521973900086  ", "+55 (21) 97390-0086"],
    ])("formats %j as %j", (value, expected) => {
        expect(formatPhone(value)).toBe(expected);
    });

    it.each([
        ["55 21 97390-0086", "+55 (21) 97390-0086"],
        ["(21) 3210-1234", "(21) 3210-1234"],
        ["+55 (11) 99999-9999", "+55 (11) 99999-9999"],
        ["14155550100", "14155550100"],
        ["+44 7911 123456", "+447911123456"],
        ["+351 912 345 678", "+351912345678"],
        ["+5511999999999 ", "+55 (11) 99999-9999"],
    ])("applies the national rules only where the digits allow it", (value, expected) => {
        expect(formatPhone(value)).toBe(expected);
    });

    it.each([
        ["+1234"],
        ["1234567890123456"],
        ["+5512345678901234"],
        ["+"],
        ["-()"],
        ["5511/9999-9999"],
        ["5511 9999#9999"],
        ["5511999999999*"],
        ["     "],
    ])("returns values outside the E.164 shape as they came", (value) => {
        expect(formatPhone(value)).toBe(value.trim());
    });

    it("returns an empty string for a missing value", () => {
        expect(formatPhone(null)).toBe("");
        expect(formatPhone(undefined)).toBe("");
    });

    it("does not guess a country code for a short number", () => {
        expect(formatPhone("55119999999")).toBe("55119999999");
        expect(formatPhone("+55 11 9999999")).toBe("+55119999999");
    });
});
