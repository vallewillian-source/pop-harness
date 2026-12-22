import { agentRingColor } from "./agentRing";
import { darkTokens, tokensByMode } from "./tokens";

const light = tokensByMode.light;

const HEX = /^#[0-9a-f]{6}$/i;

describe("agentRingColor", () => {
    it("maps every known ring colour to its token in both themes", () => {
        expect(agentRingColor(darkTokens, "cyan")).toBe(darkTokens.pophAgentRingCyan);
        expect(agentRingColor(darkTokens, "teal")).toBe(darkTokens.pophAgentRingTeal);
        expect(agentRingColor(darkTokens, "emerald")).toBe(darkTokens.pophAgentRingEmerald);
        expect(agentRingColor(darkTokens, "amber")).toBe(darkTokens.pophAgentRingAmber);
        expect(agentRingColor(darkTokens, "orange")).toBe(darkTokens.pophAgentRingOrange);
        expect(agentRingColor(darkTokens, "rose")).toBe(darkTokens.pophAgentRingRose);
        expect(agentRingColor(darkTokens, "indigo")).toBe(darkTokens.pophAgentRingIndigo);
        expect(agentRingColor(darkTokens, "blue")).toBe(darkTokens.pophAgentRingBlue);
        expect(agentRingColor(light, "emerald")).toBe(light.pophAgentRingEmerald);
        expect(agentRingColor(light, "amber")).toBe(light.pophAgentRingAmber);
    });

    it("normalizes case and surrounding whitespace", () => {
        expect(agentRingColor(darkTokens, "  Emerald ")).toBe(darkTokens.pophAgentRingEmerald);
        expect(agentRingColor(darkTokens, "TEAL")).toBe(darkTokens.pophAgentRingTeal);
    });

    it("returns a valid colour for emerald and for unknown values", () => {
        const emerald = agentRingColor(darkTokens, "emerald");
        expect(emerald).toBe(darkTokens.pophAgentRingEmerald);
        expect(emerald).toMatch(HEX);
        expect(agentRingColor(light, "emerald")).toMatch(HEX);

        const darkFallbacks = [
            agentRingColor(darkTokens, null),
            agentRingColor(darkTokens, undefined),
            agentRingColor(darkTokens, ""),
            agentRingColor(darkTokens, "purple"),
            agentRingColor(darkTokens, "emerald-ish"),
        ];
        for (const colour of darkFallbacks) {
            expect(colour).toBe(darkTokens.pophAgentRingBlue);
            expect(colour).toMatch(HEX);
        }
        const lightFallback = agentRingColor(light, "unknown");
        expect(lightFallback).toBe(light.pophAgentRingBlue);
        expect(lightFallback).toMatch(HEX);
    });
});
