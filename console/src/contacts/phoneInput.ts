import {
    DEFAULT_PHONE_COUNTRY,
    findPhoneCountryByDialDigits,
    type PhoneCountry,
} from "./phoneCountries";

export interface ParsedPhoneInput {
    readonly country: PhoneCountry;
    readonly nationalDigits: string;
}

export interface PhoneTextEditInput {
    readonly text: string;
    readonly caret: number;
}

export interface PhoneTextEditResult {
    readonly text: string;
    readonly caret: number;
    readonly country: PhoneCountry;
    readonly nationalDigits: string;
}

export function digitsOnly(value: string): string {
    return value.replace(/\D/g, "");
}

export function countDigitsBeforeCaret(text: string, caret: number): number {
    const end = Math.max(0, Math.min(caret, text.length));
    let count = 0;
    for (let index = 0; index < end; index += 1) {
        const character = text[index];
        if (character !== undefined && character >= "0" && character <= "9") {
            count += 1;
        }
    }
    return count;
}

export function caretForDigitCount(formatted: string, digitCount: number): number {
    if (digitCount <= 0) {
        for (let index = 0; index < formatted.length; index += 1) {
            const character = formatted[index];
            if (character !== undefined && character >= "0" && character <= "9") {
                return index;
            }
        }
        return 0;
    }
    let seen = 0;
    for (let index = 0; index < formatted.length; index += 1) {
        const character = formatted[index];
        if (character !== undefined && character >= "0" && character <= "9") {
            seen += 1;
            if (seen >= digitCount) return index + 1;
        }
    }
    return formatted.length;
}

export function maxNationalDigits(country: PhoneCountry): number {
    if (country.iso2 === "BR") return 11;
    if (country.iso2 === "US" || country.iso2 === "CA") return 10;
    return Math.max(8, 15 - country.dialCode.length);
}

function formatBrazilianPhone(digits: string): string {
    if (digits.length === 0) return "";
    if (digits.length <= 2) return `(${digits}`;
    const areaCode = digits.slice(0, 2);
    const rest = digits.slice(2);
    if (digits.length <= 6) return `(${areaCode}) ${rest}`;
    if (digits.length <= 10) return `(${areaCode}) ${rest.slice(0, 4)}-${rest.slice(4)}`;
    return `(${areaCode}) ${rest.slice(0, 5)}-${rest.slice(5)}`;
}

function formatNorthAmericanPhone(digits: string): string {
    if (digits.length <= 3) return digits;
    const areaCode = digits.slice(0, 3);
    const rest = digits.slice(3);
    if (rest.length <= 3) return `(${areaCode}) ${rest}`;
    return `(${areaCode}) ${rest.slice(0, 3)}-${rest.slice(3)}`;
}

function formatGenericPhone(digits: string): string {
    const groups: string[] = [];
    for (let index = 0; index < digits.length; index += 3) {
        groups.push(digits.slice(index, index + 3));
    }
    return groups.join(" ");
}

export function formatNationalPhone(nationalDigits: string, country: PhoneCountry): string {
    const digits = digitsOnly(nationalDigits).slice(0, maxNationalDigits(country));
    if (digits === "") return "";
    if (country.iso2 === "BR") return formatBrazilianPhone(digits);
    if (country.iso2 === "US" || country.iso2 === "CA") return formatNorthAmericanPhone(digits);
    return formatGenericPhone(digits);
}

export function parsePastedPhone(
    text: string,
    fallbackCountry: PhoneCountry = DEFAULT_PHONE_COUNTRY,
): ParsedPhoneInput | null {
    const trimmed = text.trim();
    if (trimmed === "") return null;
    if (/[a-zA-Z]/.test(trimmed)) return null;
    const digits = digitsOnly(trimmed);
    if (digits === "") return null;
    let internationalDigits: string | null = null;
    if (trimmed.startsWith("+")) {
        internationalDigits = digits;
    } else if (digits.startsWith("00") && digits.length > 2) {
        internationalDigits = digits.slice(2);
    }
    if (internationalDigits !== null) {
        const country = findPhoneCountryByDialDigits(internationalDigits);
        if (country !== null) {
            return {
                country,
                nationalDigits: internationalDigits
                    .slice(country.dialCode.length)
                    .slice(0, maxNationalDigits(country)),
            };
        }
        return {
            country: fallbackCountry,
            nationalDigits: digits.slice(0, maxNationalDigits(fallbackCountry)),
        };
    }
    if (digits.length > maxNationalDigits(fallbackCountry)) {
        const country = findPhoneCountryByDialDigits(digits);
        if (country !== null) {
            const nationalDigits = digits.slice(country.dialCode.length);
            if (nationalDigits.length >= 8) {
                return {
                    country,
                    nationalDigits: nationalDigits.slice(0, maxNationalDigits(country)),
                };
            }
        }
    }
    return {
        country: fallbackCountry,
        nationalDigits: digits.slice(0, maxNationalDigits(fallbackCountry)),
    };
}

export function toE164Phone(country: PhoneCountry, nationalDigits: string): string | null {
    const national = digitsOnly(nationalDigits);
    if (national === "") return null;
    const full = `${country.dialCode}${national}`;
    if (full.length < 8 || full.length > 15) return null;
    return `+${full}`;
}

export function isCompletePhone(country: PhoneCountry, nationalDigits: string): boolean {
    const national = digitsOnly(nationalDigits);
    if (country.iso2 === "BR") return national.length === 10 || national.length === 11;
    if (country.iso2 === "US" || country.iso2 === "CA") return national.length === 10;
    return toE164Phone(country, national) !== null;
}

function commonPrefixLength(first: string, second: string): number {
    const limit = Math.min(first.length, second.length);
    let index = 0;
    while (index < limit && first[index] === second[index]) index += 1;
    return index;
}

function commonSuffixLength(first: string, second: string, prefix: number): number {
    const limit = Math.min(first.length - prefix, second.length - prefix);
    let count = 0;
    while (
        count < limit &&
        first[first.length - 1 - count] === second[second.length - 1 - count]
    ) {
        count += 1;
    }
    return count;
}

function buildResult(
    country: PhoneCountry,
    nationalDigits: string,
    digitCaret: number,
): PhoneTextEditResult {
    const text = formatNationalPhone(nationalDigits, country);
    const bounded = Math.max(0, Math.min(digitCaret, nationalDigits.length));
    return {
        text,
        caret: caretForDigitCount(text, bounded),
        country,
        nationalDigits,
    };
}

export function applyPhoneTextEdit(
    previous: PhoneTextEditInput,
    next: PhoneTextEditInput,
    country: PhoneCountry,
): PhoneTextEditResult {
    const previousDigits = digitsOnly(previous.text).slice(0, maxNationalDigits(country));
    const prefix = commonPrefixLength(previous.text, next.text);
    const suffix = commonSuffixLength(previous.text, next.text, prefix);
    const inserted = next.text.slice(prefix, next.text.length - suffix);
    if (/[a-zA-Z]/.test(inserted)) {
        return {
            text: previous.text,
            caret: Math.max(0, Math.min(previous.caret, previous.text.length)),
            country,
            nationalDigits: previousDigits,
        };
    }
    const trimmedNext = next.text.trim();
    const nextDigitsOnly = digitsOnly(next.text);
    const nextIsInternational =
        trimmedNext.startsWith("+") || (nextDigitsOnly.startsWith("00") && nextDigitsOnly.length > 2);
    if (nextIsInternational && !/[a-zA-Z]/.test(next.text)) {
        const parsedWhole = parsePastedPhone(next.text, country);
        if (
            parsedWhole !== null &&
            nextDigitsOnly.length > parsedWhole.nationalDigits.length &&
            parsedWhole.nationalDigits.length > 0
        ) {
            const prefixDigitCount = trimmedNext.startsWith("+")
                ? parsedWhole.country.dialCode.length
                : parsedWhole.country.dialCode.length + 2;
            const caretDigit = countDigitsBeforeCaret(next.text, next.caret) - prefixDigitCount;
            return buildResult(parsedWhole.country, parsedWhole.nationalDigits, caretDigit);
        }
    }
    const digitsBeforeInsert = countDigitsBeforeCaret(previous.text, prefix);
    const digitsAfterInsert = previousDigits.slice(
        countDigitsBeforeCaret(previous.text, previous.text.length - suffix),
    );
    const trimmedInserted = inserted.trim();
    const isExplicitInternational =
        trimmedInserted.startsWith("+") || /^00\d/.test(trimmedInserted);
    const replacesWholeField = digitsBeforeInsert === 0 && digitsAfterInsert === "";
    if (isExplicitInternational || replacesWholeField) {
        const parsed = parsePastedPhone(inserted, country);
        if (parsed !== null) {
            const merged = `${previousDigits.slice(0, digitsBeforeInsert)}${parsed.nationalDigits}${digitsAfterInsert}`;
            const nationalDigits = merged.slice(0, maxNationalDigits(parsed.country));
            const digitCaret = Math.min(
                digitsBeforeInsert + parsed.nationalDigits.length,
                nationalDigits.length,
            );
            return buildResult(parsed.country, nationalDigits, digitCaret);
        }
    }
    const nextDigits = digitsOnly(next.text);
    if (nextDigits === previousDigits && next.text.length < previous.text.length) {
        const digitIndex = countDigitsBeforeCaret(next.text, next.caret);
        const deleteIndex = previous.caret > prefix ? digitIndex - 1 : digitIndex;
        if (deleteIndex < 0 || deleteIndex >= previousDigits.length) {
            return buildResult(country, previousDigits, digitIndex);
        }
        const nationalDigits = `${previousDigits.slice(0, deleteIndex)}${previousDigits.slice(deleteIndex + 1)}`;
        return buildResult(country, nationalDigits, deleteIndex);
    }
    if (nextDigits === previousDigits && next.text.length > previous.text.length) {
        return buildResult(
            country,
            previousDigits,
            countDigitsBeforeCaret(next.text, next.caret),
        );
    }
    const nationalDigits = nextDigits.slice(0, maxNationalDigits(country));
    return buildResult(
        country,
        nationalDigits,
        countDigitsBeforeCaret(next.text, next.caret),
    );
}
