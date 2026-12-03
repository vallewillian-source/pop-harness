import type { Integration } from "../../../api/integrations";

export type ChannelId = "whatsapp" | "site" | "element";

export type ChannelIntegration = {
    id: ChannelId;
    integration: Integration | null;
    connected: boolean;
    paused: boolean;
    state: "connected" | "connecting" | "awaiting_scan" | "disconnected" | "other";
    identifier: string | null;
};

const SITE_KINDS = ["site", "website", "web", "chat"];
const ELEMENT_KINDS = ["element", "matrix"];

const IDENTIFIER_KEYS: Record<ChannelId, string[]> = {
    whatsapp: ["numero", "number", "phone", "telefone", "phone_number", "instance"],
    site: ["url", "base_url", "endpoint", "host", "site"],
    element: ["alias", "room", "room_id", "space", "url"],
};

export const CHANNEL_IDS: readonly ChannelId[] = ["whatsapp", "site", "element"];

export function channelOfKind(kind: string): ChannelId | null {
    const normalized = kind.trim().toLowerCase();
    if (normalized === "whatsapp") return "whatsapp";
    if (SITE_KINDS.includes(normalized)) return "site";
    if (ELEMENT_KINDS.includes(normalized)) return "element";
    return null;
}

export function integrationOfKind(
    integrations: Integration[],
    channel: ChannelId,
): Integration | null {
    return integrations.find((item) => channelOfKind(item.kind) === channel) ?? null;
}

function identifierFrom(integration: Integration, channel: ChannelId): string | null {
    const config = integration.configuration;
    if (!config || typeof config !== "object") return null;
    for (const key of IDENTIFIER_KEYS[channel]) {
        const value = (config as Record<string, unknown>)[key];
        if (typeof value === "string" && value.trim() !== "") return value.trim();
        if (typeof value === "number") return String(value);
    }
    return null;
}

export function channelState(
    integrations: Integration[],
    channel: ChannelId,
): ChannelIntegration {
    const integration = integrationOfKind(integrations, channel);
    if (integration === null) {
        return {
            id: channel,
            integration: null,
            connected: false,
            paused: false,
            state: "disconnected",
            identifier: null,
        };
    }
    const paused = integration.status !== "active";
    const raw = integration.connection_state.trim().toLowerCase();
    const state: ChannelIntegration["state"] =
        raw === "connected"
            ? "connected"
            : raw === "connecting"
              ? "connecting"
              : raw === "awaiting_scan"
                ? "awaiting_scan"
                : raw === "disconnected" || raw === ""
                  ? "disconnected"
                  : "other";
    return {
        id: channel,
        integration,
        connected: state === "connected" && !paused,
        paused,
        state,
        identifier: identifierFrom(integration, channel),
    };
}
