import { describe, expect, it } from "vitest";
import { DEFAULT_PHONE_COUNTRY, findPhoneCountryByIso2 } from "./phoneCountries";
import {
    applyPhoneTextEdit,
    caretForDigitCount,
    countDigitsBeforeCaret,
    formatNationalPhone,
    isCompletePhone,
    maxNationalDigits,
    parsePastedPhone,
    toE164Phone,
} from "./phoneInput";

const brazil = DEFAULT_PHONE_COUNTRY;
const unitedStates = findPhoneCountryByIso2("US")!;
const unitedKingdom = findPhoneCountryByIso2("GB")!;

describe("formatNationalPhone for Brazil", () => {
    const cases: ReadonlyArray<readonly [string, string]> = [
        ["", ""],
        ["1", "(1"],
        ["11", "(11"],
        ["119", "(11) 9"],
        ["1191234", "(11) 9123-4"],
        ["1134567890", "(11) 3456-7890"],
        ["11912345678", "(11) 91234-5678"],
        ["119123456789", "(11) 91234-5678"],
    ];

    it.each(cases)("formats %j as %j", (digits, expected) => {
        expect(formatNationalPhone(digits, brazil)).toBe(expected);
    });

    it("strips punctuation from the input digits", () => {
        expect(formatNationalPhone("11 91234-5678", brazil)).toBe("(11) 91234-5678");
    });
});

describe("formatNationalPhone for other countries", () => {
    it("formats a United States number", () => {
        expect(formatNationalPhone("4155552671", unitedStates)).toBe("(415) 555-2671");
        expect(formatNationalPhone("4155", unitedStates)).toBe("(415) 5");
        expect(formatNationalPhone("415", unitedStates)).toBe("415");
    });

    it("groups other countries generically in threes", () => {
        expect(formatNationalPhone("2079460958", unitedKingdom)).toBe("207 946 095 8");
        expect(formatNationalPhone("", unitedKingdom)).toBe("");
    });
});

describe("parsePastedPhone", () => {
    const cases: ReadonlyArray<{
        readonly text: string;
        readonly from: string;
        readonly iso2: string;
        readonly nationalDigits: string;
    }> = [
        { text: "+55 (11) 91234-5678", from: "US", iso2: "BR", nationalDigits: "11912345678" },
        { text: "0055 11 91234-5678", from: "US", iso2: "BR", nationalDigits: "11912345678" },
        { text: "+55 11 3456-7890", from: "US", iso2: "BR", nationalDigits: "1134567890" },
        { text: "+1 (415) 555-2671", from: "BR", iso2: "US", nationalDigits: "4155552671" },
        { text: "001 415 555 2671", from: "BR", iso2: "US", nationalDigits: "4155552671" },
        { text: "0044 20 7946 0958", from: "BR", iso2: "GB", nationalDigits: "2079460958" },
        { text: "+44-20-7946-0958", from: "BR", iso2: "GB", nationalDigits: "2079460958" },
        { text: "(11) 91234-5678", from: "BR", iso2: "BR", nationalDigits: "11912345678" },
        { text: "5511912345678", from: "BR", iso2: "BR", nationalDigits: "11912345678" },
        { text: "11912345678", from: "BR", iso2: "BR", nationalDigits: "11912345678" },
        { text: "+55 11 9.1234.5678", from: "BR", iso2: "BR", nationalDigits: "11912345678" },
    ];

    it.each(cases)(
        "parses $text from $from as $iso2 $nationalDigits",
        ({ text, from, iso2, nationalDigits }) => {
            const fallback = findPhoneCountryByIso2(from) ?? brazil;
            const parsed = parsePastedPhone(text, fallback);
            expect(parsed?.country.iso2).toBe(iso2);
            expect(parsed?.nationalDigits).toBe(nationalDigits);
        },
    );

    it("returns null for text that only looks like a phone number", () => {
        expect(parsePastedPhone("call 11912345678", brazil)).toBeNull();
        expect(parsePastedPhone("hello", brazil)).toBeNull();
        expect(parsePastedPhone("contact@example.com", brazil)).toBeNull();
        expect(parsePastedPhone("11912345678 ext 42", brazil)).toBeNull();
    });

    it("returns null for empty or digit-free text", () => {
        expect(parsePastedPhone("", brazil)).toBeNull();
        expect(parsePastedPhone("   ", brazil)).toBeNull();
        expect(parsePastedPhone("+() -", brazil)).toBeNull();
    });
});

describe("phone output", () => {
    it("builds the + followed by 8 to 15 digits value", () => {
        expect(toE164Phone(brazil, "11912345678")).toBe("+5511912345678");
        expect(toE164Phone(brazil, "1134567890")).toBe("+551134567890");
        expect(toE164Phone(unitedStates, "4155552671")).toBe("+14155552671");
        expect(toE164Phone(unitedKingdom, "2079460958")).toBe("+442079460958");
    });

    it("returns null outside the 8 to 15 digit range", () => {
        expect(toE164Phone(brazil, "")).toBeNull();
        expect(toE164Phone(brazil, "123")).toBeNull();
        expect(toE164Phone(unitedKingdom, "20794609581234")).toBeNull();
    });

    it("reports Brazilian completeness at 10 or 11 national digits", () => {
        expect(isCompletePhone(brazil, "1134567890")).toBe(true);
        expect(isCompletePhone(brazil, "11912345678")).toBe(true);
        expect(isCompletePhone(brazil, "119123456")).toBe(false);
        expect(isCompletePhone(brazil, "")).toBe(false);
    });

    it("reports completeness for other countries", () => {
        expect(isCompletePhone(unitedStates, "4155552671")).toBe(true);
        expect(isCompletePhone(unitedStates, "415555267")).toBe(false);
        expect(isCompletePhone(unitedKingdom, "2079460958")).toBe(true);
    });

    it("caps national digits per country", () => {
        expect(maxNationalDigits(brazil)).toBe(11);
        expect(maxNationalDigits(unitedStates)).toBe(10);
    });
});

describe("caret helpers", () => {
    it("counts digits before the caret", () => {
        expect(countDigitsBeforeCaret("(11) 91234-5678", 0)).toBe(0);
        expect(countDigitsBeforeCaret("(11) 91234-5678", 5)).toBe(2);
        expect(countDigitsBeforeCaret("(11) 91234-5678", 15)).toBe(11);
        expect(countDigitsBeforeCaret("(11) 91234-5678", 999)).toBe(11);
    });

    it("places the caret right after the counted digit", () => {
        const formatted = "(11) 91234-5678";
        expect(caretForDigitCount(formatted, 0)).toBe(1);
        expect(caretForDigitCount(formatted, 2)).toBe(3);
        expect(caretForDigitCount(formatted, 3)).toBe(6);
        expect(caretForDigitCount(formatted, 11)).toBe(formatted.length);
        expect(caretForDigitCount(formatted, 99)).toBe(formatted.length);
        expect(caretForDigitCount("", 0)).toBe(0);
    });
});

describe("applyPhoneTextEdit typing", () => {
    it("formats the last typed digit and keeps the caret at the end", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-567", caret: 14 },
            { text: "(11) 91234-5678", caret: 15 },
            brazil,
        );
        expect(result.text).toBe("(11) 91234-5678");
        expect(result.caret).toBe(15);
        expect(result.nationalDigits).toBe("11912345678");
    });

    it("ignores an extra digit beyond the Brazilian maximum", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 15 },
            { text: "(11) 91234-56789", caret: 16 },
            brazil,
        );
        expect(result.text).toBe("(11) 91234-5678");
        expect(result.caret).toBe(15);
    });

    it("inserts a digit in the middle without moving the caret away", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 3456-7890", caret: 7 },
            { text: "(11) 34956-7890", caret: 8 },
            brazil,
        );
        expect(result.text).toBe("(11) 34956-7890");
        expect(result.caret).toBe(8);
        expect(result.nationalDigits).toBe("11349567890");
    });

    it("ignores typed letters", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 15 },
            { text: "(11) 91234-5678a", caret: 16 },
            brazil,
        );
        expect(result.text).toBe("(11) 91234-5678");
        expect(result.caret).toBe(15);
        expect(result.country.iso2).toBe("BR");
    });
});

describe("applyPhoneTextEdit deleting", () => {
    it("deletes a digit in the middle without the caret jumping", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 6 },
            { text: "(11) 1234-5678", caret: 5 },
            brazil,
        );
        expect(result.text).toBe("(11) 1234-5678");
        expect(result.caret).toBe(3);
        expect(result.nationalDigits).toBe("1112345678");
    });

    it("deletes the digit before a separator on backspace over the separator", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 11 },
            { text: "(11) 912345678", caret: 10 },
            brazil,
        );
        expect(result.text).toBe("(11) 9123-5678");
        expect(result.caret).toBe(9);
        expect(result.nationalDigits).toBe("1191235678");
    });

    it("deletes the digit after a separator on forward delete over the separator", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 10 },
            { text: "(11) 912345678", caret: 10 },
            brazil,
        );
        expect(result.text).toBe("(11) 9123-4678");
        expect(result.caret).toBe(11);
        expect(result.nationalDigits).toBe("1191234678");
    });

    it("clears the field when every digit is deleted", () => {
        const result = applyPhoneTextEdit(
            { text: "(1", caret: 2 },
            { text: "(", caret: 1 },
            brazil,
        );
        expect(result.text).toBe("");
        expect(result.nationalDigits).toBe("");
        expect(result.caret).toBe(0);
    });
});

describe("applyPhoneTextEdit paste", () => {
    it("switches the country when an international number is pasted", () => {
        const pasted = "+1 (415) 555-2671";
        const result = applyPhoneTextEdit(
            { text: "", caret: 0 },
            { text: pasted, caret: pasted.length },
            brazil,
        );
        expect(result.country.iso2).toBe("US");
        expect(result.text).toBe("(415) 555-2671");
        expect(result.caret).toBe(result.text.length);
        expect(result.nationalDigits).toBe("4155552671");
        expect(toE164Phone(result.country, result.nationalDigits)).toBe("+14155552671");
    });

    it("switches the country on a 00 paste", () => {
        const pasted = "0044 20 7946 0958";
        const result = applyPhoneTextEdit(
            { text: "", caret: 0 },
            { text: pasted, caret: pasted.length },
            brazil,
        );
        expect(result.country.iso2).toBe("GB");
        expect(result.text).toBe("207 946 095 8");
        expect(result.caret).toBe(result.text.length);
    });

    it("switches back to Brazil on a +55 paste over a finished number", () => {
        const pasted = "+55 (11) 91234-5678";
        const result = applyPhoneTextEdit(
            { text: "(415) 555-2671", caret: 14 },
            { text: pasted, caret: pasted.length },
            unitedStates,
        );
        expect(result.country.iso2).toBe("BR");
        expect(result.text).toBe("(11) 91234-5678");
        expect(result.caret).toBe(result.text.length);
    });

    it("formats a pasted local number with punctuation", () => {
        const pasted = "(11) 3456-7890";
        const result = applyPhoneTextEdit(
            { text: "", caret: 0 },
            { text: pasted, caret: pasted.length },
            brazil,
        );
        expect(result.country.iso2).toBe("BR");
        expect(result.text).toBe("(11) 3456-7890");
        expect(result.caret).toBe(result.text.length);
    });

    it("rejects pasted text that contains words", () => {
        const result = applyPhoneTextEdit(
            { text: "(11) 91234-5678", caret: 15 },
            { text: "call me at 11912345678", caret: 23 },
            brazil,
        );
        expect(result.text).toBe("(11) 91234-5678");
        expect(result.caret).toBe(15);
        expect(result.nationalDigits).toBe("11912345678");
        expect(result.country.iso2).toBe("BR");
    });

    it("rejects a word paste into an empty field", () => {
        const result = applyPhoneTextEdit(
            { text: "", caret: 0 },
            { text: "hello", caret: 5 },
            brazil,
        );
        expect(result.text).toBe("");
        expect(result.caret).toBe(0);
        expect(result.nationalDigits).toBe("");
    });
});
