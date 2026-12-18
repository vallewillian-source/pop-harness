import type { Integration } from "../../api/integrations";
import { isWhatsappKind, whatsappPhone } from "../../components/channels/channelData";

export function normalizePhoneDigits(value: string | null | undefined): string {
    return (value ?? "").replace(/\D/g, "");
}

export function findConnectedNumberConflict(
    integrations: Integration[],
    currentId: string,
    phone: string | null | undefined,
): Integration | null {
    const digits = normalizePhoneDigits(phone);
    if (digits === "") return null;
    for (const candidate of integrations) {
        if (candidate.id === currentId) continue;
        if (!isWhatsappKind(candidate.kind)) continue;
        if (candidate.connection_state !== "connected") continue;
        if (normalizePhoneDigits(whatsappPhone(candidate)) === digits) return candidate;
    }
    return null;
}
