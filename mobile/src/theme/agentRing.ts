import type { ThemeTokens } from "./tokens";

export function agentRingColor(
    tokens: ThemeTokens,
    borderColor: string | null | undefined,
): string {
    const key = (borderColor ?? "").trim().toLowerCase();
    switch (key) {
        case "cyan":
            return tokens.pophAgentRingCyan;
        case "teal":
            return tokens.pophAgentRingTeal;
        case "emerald":
            return tokens.pophAgentRingEmerald;
        case "amber":
            return tokens.pophAgentRingAmber;
        case "orange":
            return tokens.pophAgentRingOrange;
        case "rose":
            return tokens.pophAgentRingRose;
        case "indigo":
            return tokens.pophAgentRingIndigo;
        case "blue":
            return tokens.pophAgentRingBlue;
        default:
            return tokens.pophAgentRingBlue;
    }
}
