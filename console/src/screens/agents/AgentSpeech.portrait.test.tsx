import { describe, expect, it } from "vitest";
import { instructionsPortrait } from "../../testing/portraits";

const BUDGET = 800;

describe("AgentSpeech portrait", () => {
    it("stays inside the token budget", async () => {
        const sample = await instructionsPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
    });
});
