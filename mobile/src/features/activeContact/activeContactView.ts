import {
    DEFAULT_PHONE_COUNTRY,
    findPhoneCountryByDialDigits,
    type PhoneCountry,
} from "@console/contacts/phoneCountries";
import {
    digitsOnly,
    formatNationalPhone,
    parsePastedPhone,
    toE164Phone,
} from "@console/contacts/phoneInput";

export type ActiveContactPerson = {
    readonly actorId: string;
    readonly name: string;
    readonly subtitle?: string | null;
    readonly existingDirect?: boolean;
};

export type PhoneQueryOption = {
    readonly country: PhoneCountry;
    readonly nationalDigits: string;
    readonly display: string;
};

export type Translate = (key: string, params?: Record<string, string | number>) => string;

function brazilGrouped(digits: string): string {
    if (digits.length <= 2) return digits;
    const area = digits.slice(0, 2);
    const rest = digits.slice(2);
    if (digits.length <= 6) return `${area} ${rest}`;
    if (digits.length <= 10) return `${area} ${rest.slice(0, 4)}-${rest.slice(4)}`;
    return `${area} ${rest.slice(0, 5)}-${rest.slice(5)}`;
}

export function formatPhonePrefix(country: PhoneCountry, nationalDigits: string): string {
    const digits = digitsOnly(nationalDigits);
    if (digits === "") return `+${country.dialCode}`;
    if (country.iso2 === "BR") return `+${country.dialCode} ${brazilGrouped(digits)}`;
    return `+${country.dialCode} ${formatNationalPhone(digits, country)}`;
}

export function formatPhoneDisplay(phone: string | null | undefined): string | null {
    if (phone === null || phone === undefined) return null;
    const trimmed = phone.trim();
    if (trimmed === "") return null;
    const digits = digitsOnly(trimmed);
    if (!trimmed.startsWith("+") || digits.length < 8) return trimmed;
    const country = findPhoneCountryByDialDigits(digits);
    if (country === null) return trimmed;
    const national = digits.slice(country.dialCode.length);
    if (national === "") return trimmed;
    return formatPhonePrefix(country, national);
}

export function phoneQueryOption(
    query: string,
    fallbackCountry: PhoneCountry = DEFAULT_PHONE_COUNTRY,
): PhoneQueryOption | null {
    const trimmed = query.trim();
    if (trimmed === "") return null;
    if (!/^[0-9+()\-.\s]+$/.test(trimmed)) return null;
    if (digitsOnly(trimmed).length < 8) return null;
    const parsed = parsePastedPhone(trimmed, fallbackCountry);
    if (parsed === null) return null;
    if (toE164Phone(parsed.country, parsed.nationalDigits) === null) return null;
    return {
        country: parsed.country,
        nationalDigits: parsed.nationalDigits,
        display: formatPhonePrefix(parsed.country, parsed.nationalDigits),
    };
}

function normalizeText(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase()
        .trim();
}

export function filterPeople(
    people: readonly ActiveContactPerson[],
    query: string,
): readonly ActiveContactPerson[] {
    const needle = normalizeText(query);
    if (needle === "") return people;
    return people.filter((person) => {
        const haystack = normalizeText(
            `${person.name} ${person.subtitle ?? ""} ${person.actorId}`,
        );
        return haystack.includes(needle);
    });
}

export function shortNameOf(name: string): string {
    const trimmed = name.trim();
    if (trimmed === "") return "";
    const [first] = trimmed.split(/\s+/);
    return first ?? trimmed;
}

export function resultCountText(translate: Translate, count: number): string {
    return translate(
        count === 1 ? "activeContact.resultsCountOne" : "activeContact.resultsCountMany",
        { count },
    );
}

export function commonPrefixLength(first: string, second: string): number {
    const limit = Math.min(first.length, second.length);
    let index = 0;
    while (index < limit && first[index] === second[index]) index += 1;
    return index;
}

export function phoneEditCaret(previous: string, next: string): number {
    if (next.length < previous.length) return commonPrefixLength(previous, next);
    return next.length;
}

export function phoneDisplayCountry(
    phone: string | null | undefined,
    fallback: PhoneCountry,
): PhoneCountry {
    const digits = digitsOnly(phone ?? "");
    if (digits === "") return fallback;
    return findPhoneCountryByDialDigits(digits) ?? fallback;
}

export function sectionHeading(
    translate: Translate,
    source: string,
    label: string,
): string {
    if (source === "org") return translate("activeContact.sectionOrgContacts");
    return label.trim() === "" ? source : label;
}
