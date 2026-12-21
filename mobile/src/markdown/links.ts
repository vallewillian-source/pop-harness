import { Linking } from "react-native";

const ALLOWED_SCHEME = /^(https?:|mailto:|tel:)/i;
const CONTROL_CHARACTERS = /[\u0000-\u001F\u007F]/;

export function safeLinkTarget(href: string | undefined): string | null {
    if (href === undefined) return null;
    const clean = href.trim();
    if (clean === "" || !ALLOWED_SCHEME.test(clean)) return null;
    if (CONTROL_CHARACTERS.test(clean)) return null;
    return clean;
}

export async function openExternalLink(href: string): Promise<boolean> {
    const target = safeLinkTarget(href);
    if (target === null) return false;
    try {
        await Linking.openURL(target);
        return true;
    } catch {
        return false;
    }
}
