import { describe, expect, it } from "vitest";
import {
    DEFAULT_PHONE_COUNTRY,
    PHONE_COUNTRIES,
    findPhoneCountryByDialDigits,
    findPhoneCountryByIso2,
} from "./phoneCountries";

describe("phone countries", () => {
    it("defaults to Brazil", () => {
        expect(DEFAULT_PHONE_COUNTRY.iso2).toBe("BR");
        expect(DEFAULT_PHONE_COUNTRY.dialCode).toBe("55");
    });

    it("finds a country by ISO code regardless of case", () => {
        expect(findPhoneCountryByIso2("BR")?.dialCode).toBe("55");
        expect(findPhoneCountryByIso2("us")?.dialCode).toBe("1");
        expect(findPhoneCountryByIso2(" Gb ")?.iso2).toBe("GB");
    });

    it("returns null for an unknown or empty ISO code", () => {
        expect(findPhoneCountryByIso2("XX")).toBeNull();
        expect(findPhoneCountryByIso2("")).toBeNull();
        expect(findPhoneCountryByIso2("   ")).toBeNull();
    });

    it("keeps ISO codes unique", () => {
        const seen = new Set(PHONE_COUNTRIES.map((country) => country.iso2));
        expect(seen.size).toBe(PHONE_COUNTRIES.length);
    });

    it("finds the country from international digits by longest dial code", () => {
        const cases: ReadonlyArray<readonly [string, string]> = [
            ["5511912345678", "BR"],
            ["14155552671", "US"],
            ["442079460958", "GB"],
            ["18095551234", "DO"],
            ["819012345678", "JP"],
            ["34612345678", "ES"],
        ];
        for (const [digits, iso2] of cases) {
            expect(findPhoneCountryByDialDigits(digits)?.iso2).toBe(iso2);
        }
    });

    it("ignores punctuation in international digits", () => {
        expect(findPhoneCountryByDialDigits("+55 (11) 91234-5678")?.iso2).toBe("BR");
    });

    it("returns null when no dial code matches", () => {
        expect(findPhoneCountryByDialDigits("")).toBeNull();
        expect(findPhoneCountryByDialDigits("999123456")).toBeNull();
        expect(findPhoneCountryByDialDigits("abc")).toBeNull();
    });
});
