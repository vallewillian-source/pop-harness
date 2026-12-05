import { describe, expect, it } from "vitest";
import { composerPortrait } from "../../testing/portraits";

const BUDGET = 800;

describe("ConversationComposer portrait", () => {
    it("stays inside the token budget", async () => {
        const sample = await composerPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
    });
});
