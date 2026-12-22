import Constants from "expo-constants";

export type EmbeddedBrand = {
    symbol?: string;
    lockupDark?: string;
    lockupLight?: string;
};

function brandString(value: unknown): string | undefined {
    return typeof value === "string" && value.length > 0 ? value : undefined;
}

export function parseBrandExtra(extra: unknown): EmbeddedBrand | null {
    if (!extra || typeof extra !== "object") {
        return null;
    }
    const brand = (extra as Record<string, unknown>).brand;
    if (!brand || typeof brand !== "object") {
        return null;
    }
    const record = brand as Record<string, unknown>;
    const parsed: EmbeddedBrand = {};
    const symbol = brandString(record.symbol);
    if (symbol) {
        parsed.symbol = symbol;
    }
    const lockupDark = brandString(record.lockupDark);
    if (lockupDark) {
        parsed.lockupDark = lockupDark;
    }
    const lockupLight = brandString(record.lockupLight);
    if (lockupLight) {
        parsed.lockupLight = lockupLight;
    }
    return Object.keys(parsed).length > 0 ? parsed : null;
}

export function embeddedBrand(): EmbeddedBrand | null {
    try {
        return parseBrandExtra(Constants.expoConfig?.extra);
    } catch {
        return null;
    }
}
