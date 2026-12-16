import type { TranslationKey } from "../../i18n/catalog";

export const AGENT_AVATAR_COLOR_KEYS = [
    "blue",
    "cyan",
    "teal",
    "emerald",
    "amber",
    "orange",
    "rose",
    "indigo",
] as const;

export type AgentAvatarColorKey = (typeof AGENT_AVATAR_COLOR_KEYS)[number];

export type AgentAvatarColorMeta = {
    key: AgentAvatarColorKey;
    labelKey: TranslationKey;
    token: string;
};

export const AGENT_AVATAR_COLORS: readonly AgentAvatarColorMeta[] = [
    { key: "blue", labelKey: "agentAvatar.colorBlue", token: "--poph-agent-ring-blue" },
    { key: "cyan", labelKey: "agentAvatar.colorCyan", token: "--poph-agent-ring-cyan" },
    { key: "teal", labelKey: "agentAvatar.colorTeal", token: "--poph-agent-ring-teal" },
    { key: "emerald", labelKey: "agentAvatar.colorEmerald", token: "--poph-agent-ring-emerald" },
    { key: "amber", labelKey: "agentAvatar.colorAmber", token: "--poph-agent-ring-amber" },
    { key: "orange", labelKey: "agentAvatar.colorOrange", token: "--poph-agent-ring-orange" },
    { key: "rose", labelKey: "agentAvatar.colorRose", token: "--poph-agent-ring-rose" },
    { key: "indigo", labelKey: "agentAvatar.colorIndigo", token: "--poph-agent-ring-indigo" },
];

export function agentRingToken(key: AgentAvatarColorKey): string {
    return `var(--poph-agent-ring-${key})`;
}

export function normalizeAgentAvatarColor(
    value: string | null | undefined,
): AgentAvatarColorKey {
    if (typeof value !== "string") return "blue";
    const normalized = value.trim().toLowerCase();
    return (AGENT_AVATAR_COLOR_KEYS as readonly string[]).includes(normalized)
        ? (normalized as AgentAvatarColorKey)
        : "blue";
}

export function agentRingAccent(value: string | null | undefined): string {
    return agentRingToken(normalizeAgentAvatarColor(value));
}
