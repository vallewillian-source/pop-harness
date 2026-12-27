import { Linking } from "react-native";
import type { ContactDetail } from "@console/api/contacts";

export type ContactConversation = ContactDetail["conversations"][number];
export type ContactOriginDetail = ContactDetail["origins"][number];

export type ContactDetailsFields = {
    about: string;
    email: string;
    websites: string[];
    description: string;
};

const EMPTY_DETAILS: ContactDetailsFields = {
    about: "",
    email: "",
    websites: [],
    description: "",
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function cleanText(value: unknown): string {
    if (typeof value !== "string") return "";
    return value.replace(/[\u0000-\u001F\u007F]/g, "").trim();
}

function websiteList(value: unknown): string[] {
    if (typeof value === "string") {
        const single = cleanText(value);
        return single === "" ? [] : [single];
    }
    if (!Array.isArray(value)) return [];
    const result: string[] = [];
    for (const entry of value) {
        const clean = cleanText(entry);
        if (clean !== "") result.push(clean);
    }
    return result;
}

export function parseContactDetails(raw: unknown): ContactDetailsFields {
    if (!isRecord(raw)) return EMPTY_DETAILS;
    if (raw["version"] !== undefined && raw["version"] !== 1) return EMPTY_DETAILS;
    const business = isRecord(raw["business"]) ? raw["business"] : {};
    return {
        about: cleanText(raw["about"]),
        email: cleanText(business["email"]),
        websites: websiteList(business["website"]),
        description: cleanText(business["description"]),
    };
}

export function hasContactDetails(fields: ContactDetailsFields): boolean {
    return (
        fields.about !== "" ||
        fields.email !== "" ||
        fields.websites.length > 0 ||
        fields.description !== ""
    );
}

export function isWebLink(value: string): boolean {
    const clean = value.trim();
    if (clean === "") return false;
    if (/[\u0000-\u001F\u007F\s]/.test(clean)) return false;
    if (!/^https?:\/\//i.test(clean)) return false;
    try {
        const parsed = new URL(clean);
        return parsed.protocol === "http:" || parsed.protocol === "https:";
    } catch {
        return false;
    }
}

export async function openContactLink(value: string): Promise<boolean> {
    if (!isWebLink(value)) return false;
    try {
        await Linking.openURL(value.trim());
        return true;
    } catch {
        return false;
    }
}

const CHANNEL_KEYS: Record<string, string> = {
    whatsapp: "inbox.channelWhatsapp",
    site: "inbox.channelSite",
    matrix: "inbox.channelMatrix",
};

export function contactChannelName(
    origins: readonly ContactOriginDetail[],
    conversation: ContactConversation,
    translate: (key: string) => string,
): string {
    const integrationId = conversation.integration_id ?? null;
    if (integrationId !== null) {
        const origin = origins.find(
            (candidate) =>
                candidate.integration_id === integrationId &&
                candidate.label.trim() !== "",
        );
        if (origin !== undefined) return origin.label.trim();
    }
    const key = CHANNEL_KEYS[conversation.channel];
    if (key !== undefined) return translate(key);
    const label = conversation.channel.trim();
    return label === "" ? "—" : label;
}

export function conversationStatusKey(status: string): string | null {
    switch (status) {
        case "open":
            return "contacts.conversationStatusOpen";
        case "transferred":
            return "contacts.conversationStatusTransferred";
        case "closed":
            return "contacts.conversationStatusClosed";
        default:
            return null;
    }
}

export function recentConversations(
    conversations: readonly ContactConversation[],
): ContactConversation[] {
    return conversations.slice(0, 5);
}

export function copyablePhone(phone: string | null | undefined): string {
    return typeof phone === "string" ? phone.trim() : "";
}
