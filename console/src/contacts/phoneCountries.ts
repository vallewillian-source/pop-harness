export interface PhoneCountry {
    readonly iso2: string;
    readonly dialCode: string;
    readonly name: string;
}

export const PHONE_COUNTRIES: readonly PhoneCountry[] = [
    { iso2: "BR", dialCode: "55", name: "Brazil" },
    { iso2: "US", dialCode: "1", name: "United States" },
    { iso2: "CA", dialCode: "1", name: "Canada" },
    { iso2: "MX", dialCode: "52", name: "Mexico" },
    { iso2: "AR", dialCode: "54", name: "Argentina" },
    { iso2: "CL", dialCode: "56", name: "Chile" },
    { iso2: "CO", dialCode: "57", name: "Colombia" },
    { iso2: "PE", dialCode: "51", name: "Peru" },
    { iso2: "VE", dialCode: "58", name: "Venezuela" },
    { iso2: "UY", dialCode: "598", name: "Uruguay" },
    { iso2: "PY", dialCode: "595", name: "Paraguay" },
    { iso2: "BO", dialCode: "591", name: "Bolivia" },
    { iso2: "EC", dialCode: "593", name: "Ecuador" },
    { iso2: "GT", dialCode: "502", name: "Guatemala" },
    { iso2: "CU", dialCode: "53", name: "Cuba" },
    { iso2: "DO", dialCode: "1809", name: "Dominican Republic" },
    { iso2: "PA", dialCode: "507", name: "Panama" },
    { iso2: "CR", dialCode: "506", name: "Costa Rica" },
    { iso2: "ES", dialCode: "34", name: "Spain" },
    { iso2: "PT", dialCode: "351", name: "Portugal" },
    { iso2: "FR", dialCode: "33", name: "France" },
    { iso2: "DE", dialCode: "49", name: "Germany" },
    { iso2: "IT", dialCode: "39", name: "Italy" },
    { iso2: "GB", dialCode: "44", name: "United Kingdom" },
    { iso2: "IE", dialCode: "353", name: "Ireland" },
    { iso2: "NL", dialCode: "31", name: "Netherlands" },
    { iso2: "BE", dialCode: "32", name: "Belgium" },
    { iso2: "CH", dialCode: "41", name: "Switzerland" },
    { iso2: "AT", dialCode: "43", name: "Austria" },
    { iso2: "SE", dialCode: "46", name: "Sweden" },
    { iso2: "NO", dialCode: "47", name: "Norway" },
    { iso2: "DK", dialCode: "45", name: "Denmark" },
    { iso2: "FI", dialCode: "358", name: "Finland" },
    { iso2: "PL", dialCode: "48", name: "Poland" },
    { iso2: "TR", dialCode: "90", name: "Turkey" },
    { iso2: "RU", dialCode: "7", name: "Russia" },
    { iso2: "KZ", dialCode: "7", name: "Kazakhstan" },
    { iso2: "UA", dialCode: "380", name: "Ukraine" },
    { iso2: "GR", dialCode: "30", name: "Greece" },
    { iso2: "CZ", dialCode: "420", name: "Czech Republic" },
    { iso2: "HU", dialCode: "36", name: "Hungary" },
    { iso2: "RO", dialCode: "40", name: "Romania" },
    { iso2: "IL", dialCode: "972", name: "Israel" },
    { iso2: "AE", dialCode: "971", name: "United Arab Emirates" },
    { iso2: "SA", dialCode: "966", name: "Saudi Arabia" },
    { iso2: "EG", dialCode: "20", name: "Egypt" },
    { iso2: "ZA", dialCode: "27", name: "South Africa" },
    { iso2: "NG", dialCode: "234", name: "Nigeria" },
    { iso2: "KE", dialCode: "254", name: "Kenya" },
    { iso2: "MA", dialCode: "212", name: "Morocco" },
    { iso2: "IN", dialCode: "91", name: "India" },
    { iso2: "PK", dialCode: "92", name: "Pakistan" },
    { iso2: "BD", dialCode: "880", name: "Bangladesh" },
    { iso2: "LK", dialCode: "94", name: "Sri Lanka" },
    { iso2: "CN", dialCode: "86", name: "China" },
    { iso2: "JP", dialCode: "81", name: "Japan" },
    { iso2: "KR", dialCode: "82", name: "South Korea" },
    { iso2: "TW", dialCode: "886", name: "Taiwan" },
    { iso2: "HK", dialCode: "852", name: "Hong Kong" },
    { iso2: "AU", dialCode: "61", name: "Australia" },
    { iso2: "NZ", dialCode: "64", name: "New Zealand" },
    { iso2: "SG", dialCode: "65", name: "Singapore" },
    { iso2: "MY", dialCode: "60", name: "Malaysia" },
    { iso2: "ID", dialCode: "62", name: "Indonesia" },
    { iso2: "PH", dialCode: "63", name: "Philippines" },
    { iso2: "TH", dialCode: "66", name: "Thailand" },
    { iso2: "VN", dialCode: "84", name: "Vietnam" },
];

export const DEFAULT_PHONE_COUNTRY: PhoneCountry = PHONE_COUNTRIES[0]!;

export function findPhoneCountryByIso2(iso2: string): PhoneCountry | null {
    const needle = iso2.trim().toUpperCase();
    if (needle === "") return null;
    for (const country of PHONE_COUNTRIES) {
        if (country.iso2 === needle) return country;
    }
    return null;
}

export function findPhoneCountryByDialDigits(digits: string): PhoneCountry | null {
    const clean = digits.replace(/\D/g, "");
    if (clean === "") return null;
    let best: PhoneCountry | null = null;
    for (const country of PHONE_COUNTRIES) {
        if (!clean.startsWith(country.dialCode)) continue;
        if (best === null || country.dialCode.length > best.dialCode.length) {
            best = country;
        }
    }
    return best;
}
