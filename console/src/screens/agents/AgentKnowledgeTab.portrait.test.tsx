import { describe, expect, it } from "vitest";
import { knowledgePortrait } from "../../testing/portraits";

const BUDGET = 800;

describe("AgentKnowledgeTab portrait", () => {
    it("stays inside the token budget", async () => {
        const sample = await knowledgePortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
    });
});
