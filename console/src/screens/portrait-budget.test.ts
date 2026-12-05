import { describe, expect, it } from "vitest";
import { allPortraits, type PortraitSample } from "../testing/portraits";

const MEDIAN_BUDGET = 800;
const P95_BUDGET = 2_000;

function nearestRank(values: number[], percentile: number): number {
    const sorted = [...values].sort((left, right) => left - right);
    const rank = Math.ceil((percentile / 100) * sorted.length);
    return sorted[Math.max(0, rank - 1)] ?? 0;
}

function renderReport(samples: PortraitSample[]): string {
    return samples
        .map(
            (sample) =>
                `${sample.screen.route}: ${sample.tokens} tokens\n${sample.portrait}`,
        )
        .join("\n\n");
}

describe("pilot portrait budget", () => {
    it("keeps the median at or below 800 and the p95 at or below 2000 across the three screens", async () => {
        const samples = await allPortraits();
        const values = samples.map((sample) => sample.tokens);
        const median = nearestRank(values, 50);
        const p95 = nearestRank(values, 95);

        expect(
            median,
            `median portrait is ${median} estimated tokens (budget ${MEDIAN_BUDGET}):\n\n${renderReport(samples)}`,
        ).toBeLessThanOrEqual(MEDIAN_BUDGET);
        expect(
            p95,
            `p95 portrait is ${p95} estimated tokens (budget ${P95_BUDGET}):\n\n${renderReport(samples)}`,
        ).toBeLessThanOrEqual(P95_BUDGET);
    });
});
