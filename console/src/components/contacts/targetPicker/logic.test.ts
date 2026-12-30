import { describe, expect, it } from "vitest";
import { filterTargetSections, normalizeTargetSearch, phoneChoiceFromQuery } from "./logic";
import type { TargetPickerSection } from "./types";

const sections: readonly TargetPickerSection[] = [
    {
        id: "team",
        label: "Team",
        options: [{ id: "alice", label: "Alice Baker", description: "Operator" }],
    },
    {
        id: "whatsapp",
        label: "WhatsApp",
        options: [
            { id: "bruno", label: "Bruno Costa", description: "+55 11 98765-4321" },
            { id: "accented", label: `Ren${String.fromCharCode(0xe9)}e Laurent`, description: "+55 21 3456-7890" },
        ],
    },
];

describe("phoneChoiceFromQuery", () => {
    it("turns a complete Brazilian mobile query into a formatted suggestion", () => {
        const choice = phoneChoiceFromQuery("11 91234-5678");
        expect(choice).not.toBeNull();
        expect(choice?.e164).toBe("+5511912345678");
        expect(choice?.country.iso2).toBe("BR");
        expect(choice?.nationalDigits).toBe("11912345678");
        expect(choice?.display).toBe("+55 (11) 91234-5678");
    });

    it.each([
        ["+55 (11) 91234-5678", "+5511912345678"],
        ["0055 11 91234-5678", "+5511912345678"],
        ["1134567890", "+551134567890"],
        ["+1 (415) 555-2671", "+14155552671"],
        ["0044 20 7946 0958", "+442079460958"],
    ])("parses %s as %s", (query, expected) => {
        expect(phoneChoiceFromQuery(query)?.e164).toBe(expected);
    });

    it.each(["", "   ", "hello", "11 9123", "11 91234", "call 11912345678", "contact@example.com"])(
        "returns no suggestion for %j",
        (query) => {
            expect(phoneChoiceFromQuery(query)).toBeNull();
        },
    );

    it("uses the provided fallback country for a local number", () => {
        const unitedStates = phoneChoiceFromQuery("415 555-2671", {
            iso2: "US",
            dialCode: "1",
            name: "United States",
        });
        expect(unitedStates?.e164).toBe("+14155552671");
        expect(unitedStates?.display).toBe("+1 (415) 555-2671");
    });
});

describe("filterTargetSections", () => {
    it("returns the same sections for an empty query", () => {
        expect(filterTargetSections(sections, "")).toBe(sections);
        expect(filterTargetSections(sections, "   ")).toBe(sections);
    });

    it("matches labels case-insensitively and keeps only sections with matches", () => {
        const filtered = filterTargetSections(sections, "ALICE");
        expect(filtered).toHaveLength(1);
        expect(filtered[0]?.id).toBe("team");
        expect(filtered[0]?.options.map((option) => option.id)).toEqual(["alice"]);
    });

    it("ignores diacritics in labels", () => {
        expect(normalizeTargetSearch("Ren\u00e9e")).toBe("renee");
        const filtered = filterTargetSections(sections, "renee");
        expect(filtered[0]?.options.map((option) => option.id)).toEqual(["accented"]);
    });

    it("matches phone digits inside descriptions", () => {
        const filtered = filterTargetSections(sections, "98765");
        expect(filtered).toHaveLength(1);
        expect(filtered[0]?.options.map((option) => option.id)).toEqual(["bruno"]);
    });

    it("matches a pasted international prefix by description digits", () => {
        const filtered = filterTargetSections(sections, "+1 415");
        expect(filtered).toHaveLength(0);
        const withUs = [
            ...sections,
            {
                id: "site",
                label: "Site",
                options: [{ id: "us", label: "Dana Fox", description: "+1 (415) 555-2671" }],
            },
        ];
        expect(filterTargetSections(withUs, "415 555")[0]?.options[0]?.id).toBe("us");
    });

    it("returns an empty list when nothing matches", () => {
        expect(filterTargetSections(sections, "zzz")).toEqual([]);
    });
});
