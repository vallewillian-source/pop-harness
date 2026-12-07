import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import type { TestConversation } from "../../api/testChat";
import { SITE_KINDS } from "../channels/channelData";

export type AssistantHealthKind = "live" | "disconnected" | "no-channel" | "paused" | "archived";
export type AssistantTone = "success" | "warning" | "danger" | "muted";
export type AssistantChannelKind = "whatsapp" | "site" | "element";
export type AssistantChannel = { kind: AssistantChannelKind; connected: boolean };
export type AssistantFix = { kind: "connect" | "reconnect"; channel: AssistantChannelKind | null };

export type AssistantHealth = {
    kind: AssistantHealthKind;
    tone: AssistantTone;
    channels: AssistantChannel[];
    fix: AssistantFix | null;
    lastTestAt: number | null;
    rank: number;
};

const CHANNEL_ORDER: readonly AssistantChannelKind[] = ["whatsapp", "site", "element"];

function channelKind(kind: string): AssistantChannelKind | null {
    const normalized = kind.trim().toLowerCase();
    if (normalized === "whatsapp") return "whatsapp";
    if (SITE_KINDS.includes(normalized)) return "site";
    if (normalized === "element") return "element";
    return null;
}

function newestTestAt(tests: TestConversation[] | undefined): number | null {
    if (tests === undefined || tests.length === 0) return null;
    let newest: number | null = null;
    for (const test of tests) {
        const at = test.last_message_at ?? test.updated_at;
        if (newest === null || at > newest) newest = at;
    }
    return newest;
}

function collapseChannels(integrations: Integration[]): AssistantChannel[] {
    const connected = new Map<AssistantChannelKind, boolean>();
    for (const integration of integrations) {
        if (integration.status !== "active") continue;
        const kind = channelKind(integration.kind);
        if (kind === null) continue;
        const isConnected = integration.connection_state === "connected";
        connected.set(kind, (connected.get(kind) ?? false) || isConnected);
    }
    return CHANNEL_ORDER.filter((kind) => connected.has(kind)).map((kind) => ({
        kind,
        connected: connected.get(kind) === true,
    }));
}

export function assistantHealth(
    agent: Agent,
    integrations: Integration[] | undefined,
    tests: TestConversation[] | undefined,
): AssistantHealth {
    const channels = collapseChannels(integrations ?? []);
    const lastTestAt = newestTestAt(tests);
    const firstDisconnected = channels.find((channel) => !channel.connected)?.kind ?? null;

    if (agent.status === "archived") {
        return {
            kind: "archived",
            tone: "muted",
            channels,
            fix: null,
            lastTestAt,
            rank: 6,
        };
    }
    if (agent.status !== "active") {
        return {
            kind: "paused",
            tone: "muted",
            channels,
            fix: null,
            lastTestAt,
            rank: 5,
        };
    }
    if (channels.length > 0 && channels.every((channel) => !channel.connected)) {
        return {
            kind: "disconnected",
            tone: "danger",
            channels,
            fix: { kind: "reconnect", channel: firstDisconnected },
            lastTestAt,
            rank: 0,
        };
    }
    if (channels.length === 0) {
        return {
            kind: "no-channel",
            tone: "warning",
            channels,
            fix: { kind: "connect", channel: null },
            lastTestAt,
            rank: 2,
        };
    }
    if (firstDisconnected !== null) {
        return {
            kind: "live",
            tone: "success",
            channels,
            fix: { kind: "reconnect", channel: firstDisconnected },
            lastTestAt,
            rank: 1,
        };
    }
    return {
        kind: "live",
        tone: "success",
        channels,
        fix: null,
        lastTestAt,
        rank: lastTestAt === null ? 3 : 4,
    };
}
