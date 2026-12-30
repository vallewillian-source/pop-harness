import { DEFAULT_PHONE_COUNTRY, type PhoneCountry } from "../../../contacts/phoneCountries";
import {
    formatNationalPhone,
    isCompletePhone,
    parsePastedPhone,
    toE164Phone,
} from "../../../contacts/phoneInput";
import type { TargetPickerPhoneChoice, TargetPickerSection } from "./types";

function digitsOnly(value: string): string {
    return value.replace(/\D/g, "");
}

export function normalizeTargetSearch(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase()
        .trim();
}

export function phoneChoiceFromQuery(
    query: string,
    fallbackCountry: PhoneCountry = DEFAULT_PHONE_COUNTRY,
): TargetPickerPhoneChoice | null {
    const parsed = parsePastedPhone(query, fallbackCountry);
    if (parsed === null) return null;
    if (!isCompletePhone(parsed.country, parsed.nationalDigits)) return null;
    const e164 = toE164Phone(parsed.country, parsed.nationalDigits);
    if (e164 === null) return null;
    const national = formatNationalPhone(parsed.nationalDigits, parsed.country);
    if (national === "") return null;
    return {
        e164,
        display: `+${parsed.country.dialCode} ${national}`,
        country: parsed.country,
        nationalDigits: parsed.nationalDigits,
    };
}

export function filterTargetSections(
    sections: readonly TargetPickerSection[],
    query: string,
): readonly TargetPickerSection[] {
    const normalized = normalizeTargetSearch(query);
    if (normalized === "") return sections;
    const queryDigits = digitsOnly(query);
    const hasLetters = /[a-z]/.test(normalized);
    const filtered: TargetPickerSection[] = [];
    for (const section of sections) {
        const options = section.options.filter((option) => {
            const label = normalizeTargetSearch(option.label);
            const description = normalizeTargetSearch(option.description ?? "");
            if (hasLetters || queryDigits === "") {
                return label.includes(normalized) || description.includes(normalized);
            }
            const optionDigits = `${digitsOnly(option.label)}${digitsOnly(option.description ?? "")}`;
            return optionDigits.includes(queryDigits);
        });
        if (options.length > 0) {
            filtered.push({ ...section, options });
        }
    }
    return filtered;
}
