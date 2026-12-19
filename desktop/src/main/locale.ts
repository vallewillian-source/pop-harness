import type { Locale } from "../shared/bridge.js";

export function resolveLocale(raw: string): Locale {
    if (typeof raw === "string" && raw.trim().toLowerCase().startsWith("pt")) {
        return "pt-BR";
    }
    return "en-US";
}
