import { findPhoneCountryByIso2 } from "@console/contacts/phoneCountries";
import { translate } from "../../i18n";
import {
    commonPrefixLength,
    filterPeople,
    formatPhoneDisplay,
    formatPhonePrefix,
    phoneDisplayCountry,
    phoneEditCaret,
    phoneQueryOption,
    resultCountText,
    sectionHeading,
    shortNameOf,
} from "./activeContactView";
import { PEOPLE } from "./testFixtures";

const brazil = findPhoneCountryByIso2("BR")!;
const unitedStates = findPhoneCountryByIso2("US")!;

describe("formatPhonePrefix", () => {
    it("formats Brazilian mobile and landline digits with the country code", () => {
        expect(formatPhonePrefix(brazil, "11912345678")).toBe("+55 11 91234-5678");
        expect(formatPhonePrefix(brazil, "1134567890")).toBe("+55 11 3456-7890");
    });

    it("formats other countries with the generic grouping", () => {
        expect(formatPhonePrefix(unitedStates, "4155552671")).toBe("+1 (415) 555-2671");
    });
});

describe("formatPhoneDisplay", () => {
    it("turns E.164 values into readable numbers", () => {
        expect(formatPhoneDisplay("+5511987654321")).toBe("+55 11 98765-4321");
        expect(formatPhoneDisplay("+14155552671")).toBe("+1 (415) 555-2671");
    });

    it("keeps unknown text and returns null for empty values", () => {
        expect(formatPhoneDisplay(null)).toBeNull();
        expect(formatPhoneDisplay("   ")).toBeNull();
        expect(formatPhoneDisplay("Sales line")).toBe("Sales line");
    });
});

describe("phoneQueryOption", () => {
    it("offers a Brazilian number for local and international phone-like queries", () => {
        expect(phoneQueryOption("11 91234-5678", brazil)).toEqual({
            country: brazil,
            nationalDigits: "11912345678",
            display: "+55 11 91234-5678",
        });
        expect(phoneQueryOption("+55 (11) 91234-5678", brazil)?.nationalDigits).toBe(
            "11912345678",
        );
    });

    it("changes the country when the query carries another country code", () => {
        const option = phoneQueryOption("+1 (415) 555-2671", brazil);
        expect(option?.country.iso2).toBe("US");
        expect(option?.nationalDigits).toBe("4155552671");
        expect(option?.display).toBe("+1 (415) 555-2671");
    });

    it("rejects names, e-mails, empty text and short digit runs", () => {
        expect(phoneQueryOption("", brazil)).toBeNull();
        expect(phoneQueryOption("ana", brazil)).toBeNull();
        expect(phoneQueryOption("ana 11912345678", brazil)).toBeNull();
        expect(phoneQueryOption("contact@example.com", brazil)).toBeNull();
        expect(phoneQueryOption("119", brazil)).toBeNull();
    });
});

describe("person filtering", () => {
    it("matches names and subtitles ignoring case and accents", () => {
        expect(filterPeople(PEOPLE, "leo").map((person) => person.actorId)).toEqual([
            "user:leo",
        ]);
        expect(filterPeople(PEOPLE, "reception").map((person) => person.actorId)).toEqual([
            "user:bia",
        ]);
        expect(filterPeople(PEOPLE, "USER:BIA").map((person) => person.actorId)).toEqual([
            "user:bia",
        ]);
        expect(
            filterPeople([{ actorId: "user:renee", name: "Rene\u0301e Park" }], "renee").map(
                (person) => person.actorId,
            ),
        ).toEqual(["user:renee"]);
        expect(filterPeople(PEOPLE, "  ")).toBe(PEOPLE);
    });
});

describe("small view helpers", () => {
    it("returns the first name for the takeover hint", () => {
        expect(shortNameOf("Leo Mendes")).toBe("Leo");
        expect(shortNameOf("  ")).toBe("");
        expect(shortNameOf("Bia")).toBe("Bia");
    });

    it("pluralizes the result count", () => {
        expect(resultCountText(translate, 1)).toBe(
            translate("activeContact.resultsCountOne", { count: 1 }),
        );
        expect(resultCountText(translate, 4)).toBe(
            translate("activeContact.resultsCountMany", { count: 4 }),
        );
    });

    it("uses the catalogue heading for the company section and keeps channel labels", () => {
        expect(sectionHeading(translate, "org", "Company contacts")).toBe(
            translate("activeContact.sectionOrgContacts"),
        );
        expect(sectionHeading(translate, "int_whatsapp", "WhatsApp")).toBe("WhatsApp");
    });

    it("derives the edit caret from appended and removed text", () => {
        expect(commonPrefixLength("(11) 9123", "(11) 91234")).toBe(9);
        expect(phoneEditCaret("(11) 9123", "(11) 91234")).toBe(10);
        expect(phoneEditCaret("(11) 91234", "(11) 9124")).toBe(8);
    });

    it("finds the country from an E.164 value and falls back otherwise", () => {
        expect(phoneDisplayCountry("+14155552671", brazil).iso2).toBe("US");
        expect(phoneDisplayCountry("", brazil).iso2).toBe("BR");
        expect(phoneDisplayCountry("not a phone", brazil).iso2).toBe("BR");
    });
});
